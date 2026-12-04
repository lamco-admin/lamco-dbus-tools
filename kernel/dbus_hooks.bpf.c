// SPDX-License-Identifier: GPL-2.0 OR MIT
/*
 * The kernel-level part of lamco-dbus-tools: Stamps at send and at receive on
 * every bus socket, and the refusal of a connection to one.
 *
 * Every write to and read from a local stream socket passes the two hooks on
 * unix_stream_sendmsg and unix_stream_recvmsg. A socket is a bus's when its
 * own address or its peer's is a path in `buses`: The bus's side of a
 * connection is bound to the bus's address, and a client's peer is that side,
 * whatever address the client's own socket has.
 * For a bus socket, each D-Bus message that starts in the bytes moved is
 * reported with its serial, its reply serial, and the kernel's monotonic
 * clock at the end of the call, the clock the recorder stamps with.
 *
 * A message is found by its fixed 16-byte header and the length it gives, so
 * each direction of each socket keeps where the next header starts. A
 * connection's first bytes are the authentication lines, ended by the
 * client's "BEGIN\r\n", and a connection already running when the hooks were
 * loaded is taken up at the first call that starts with a valid header.
 */
#include "types.h"
#include <bpf/bpf_helpers.h>
#include <bpf/bpf_tracing.h>
#include <bpf/bpf_core_read.h>

char LICENSE[] SEC("license") = "Dual MIT/GPL";

#define EPERM 1
#define MAX_SEGS 4
#define MAX_MESSAGES 16
#define MAX_FIELDS 12
#define SCAN 128

enum direction {
	SEND = 0,
	RECV = 1,
};

enum kind {
	KIND_MESSAGE = 1,
	KIND_REFUSED = 2,
	KIND_LOST = 3,
};

struct bus_path {
	u32 len;
	char path[108];
};

/* One event in the ring, read by dbuskeep. The layout is the contract with
 * src/kernel/event.rs. */
struct event {
	u64 at_ns;
	u64 sock;
	u64 peer;
	u64 cgroup;
	u64 offset;
	u32 tgid;
	u32 bus;
	u32 serial;
	u32 reply_serial;
	u32 length;
	u8 kind;
	u8 direction;
	u8 msg_type;
	u8 flags;
	/* When the write or read began: A message becomes readable at some
	 * moment between the two stamps of its write. */
	u64 begun_ns;
};

struct stream_key {
	u64 sock;
	u32 direction;
	u32 pad;
};

struct stream {
	u64 total;
	u64 next_header;
	u32 synced;
	u32 pad;
};

struct pending {
	u64 begun_ns;
	u64 sock;
	u64 base[MAX_SEGS];
	u64 len[MAX_SEGS];
	u32 segs;
	u32 bus;
};

struct refuse_key {
	u64 cgroup;
	u32 bus;
	u32 pad;
};

/* What a read sees of one message's start. */
struct header {
	u8 endian;
	u8 msg_type;
	u8 flags;
	u8 version;
	u32 body_len;
	u32 serial;
	u32 fields_len;
};

struct {
	__uint(type, BPF_MAP_TYPE_HASH);
	__uint(max_entries, 64);
	__type(key, struct bus_path);
	__type(value, u32);
} buses SEC(".maps");

/* The lengths of the watched buses' addresses, a nonzero byte at each: A
 * socket whose address is of any other length isn't a bus's, and is passed
 * without its address being copied or looked up. Most named sockets on a
 * machine are such, and this is most of the hooks' cost to them. */
struct {
	__uint(type, BPF_MAP_TYPE_ARRAY);
	__uint(max_entries, 128);
	__type(key, u32);
	__type(value, u8);
} lengths SEC(".maps");

struct {
	__uint(type, BPF_MAP_TYPE_LRU_HASH);
	__uint(max_entries, 16384);
	__type(key, struct stream_key);
	__type(value, struct stream);
} streams SEC(".maps");

struct {
	__uint(type, BPF_MAP_TYPE_HASH);
	__uint(max_entries, 4096);
	__type(key, u64);
	__type(value, struct pending);
} pendings SEC(".maps");

struct {
	__uint(type, BPF_MAP_TYPE_HASH);
	__uint(max_entries, 256);
	__type(key, struct refuse_key);
	__type(value, u32);
} refusals SEC(".maps");

struct {
	__uint(type, BPF_MAP_TYPE_RINGBUF);
	__uint(max_entries, 1 << 22);
} events SEC(".maps");

/* Counters dbuskeep reports: 0 events the ring had no room for, 1 headers
 * that didn't parse where one was due, 2 headers split across two segments. */
struct {
	__uint(type, BPF_MAP_TYPE_PERCPU_ARRAY);
	__uint(max_entries, 4);
	__type(key, u32);
	__type(value, u64);
} counters SEC(".maps");

static __always_inline void count(u32 which)
{
	u64 *n = bpf_map_lookup_elem(&counters, &which);
	if (n)
		*n += 1;
}

static __always_inline u32 swap32(u32 v)
{
	return ((v & 0xff) << 24) | ((v & 0xff00) << 8) | ((v >> 8) & 0xff00) | (v >> 24);
}

static __always_inline u32 read_u32(const u8 *b, u8 endian)
{
	u32 v = (u32)b[0] | ((u32)b[1] << 8) | ((u32)b[2] << 16) | ((u32)b[3] << 24);
	return endian == 'B' ? swap32(v) : v;
}

/* The bus whose address is `addr`, or 0. */
static __always_inline u32 bus_at(struct unix_address *addr)
{
	if (!addr)
		return 0;
	struct bus_path key = {};
	int len = BPF_CORE_READ(addr, len) - (int)sizeof(unsigned short);
	if (len <= 0)
		return 0;
	if (len > 108)
		len = 108;
	u32 at = len;
	u8 *known = bpf_map_lookup_elem(&lengths, &at);
	if (!known || !*known)
		return 0;
	key.len = len;
	/* `name` is a zero-length array in the kernel's own types, which aya
	 * won't index into, so only the field's offset is relocated, and
	 * sun_path follows the two bytes of sun_family, by the socket ABI. */
	const char *path = (const char *)addr + bpf_core_field_offset(struct unix_address, name) + 2;
	/* The verifier must see the size bounded at the call itself. clang 14
	 * folded `len & 127` into a signed range from the subtraction above,
	 * and the verifier refused the program for a size that could be
	 * negative (on Fedora 44's kernel 7.3.4), though clang 19 compiled it
	 * so the verifier passed it. The barrier keeps the compiler from
	 * reasoning past this point, so the bound is checked on the register
	 * that's passed. */
	u32 size = len;
	asm volatile("" : "+r"(size));
	if (size == 0 || size > sizeof(key.path))
		return 0;
	bpf_probe_read_kernel(key.path, size, path);
	u32 *bus = bpf_map_lookup_elem(&buses, &key);
	return bus ? *bus : 0;
}

/* The bus a socket belongs to, by its own address or its peer's, or 0. A
 * client's socket can have an address of its own that isn't the bus's: One
 * that asks for its peer's credentials before connecting, as sd-bus does, is
 * given an abstract address by the kernel, so the peer's is looked at too. */
static __always_inline u32 bus_of(struct sock *sk)
{
	struct unix_sock *us = (struct unix_sock *)sk;
	u32 bus = bus_at(BPF_CORE_READ(us, addr));
	if (bus)
		return bus;
	struct unix_sock *peer = (struct unix_sock *)BPF_CORE_READ(us, peer);
	if (!peer)
		return 0;
	return bus_at(BPF_CORE_READ(peer, addr));
}

/* Copy n bytes at offset `at` of the call's buffers, within one segment. */
static __always_inline int read_at(struct pending *p, u64 at, void *dst, u32 n)
{
	u64 off = at;
	for (int i = 0; i < MAX_SEGS; i++) {
		if (i >= p->segs)
			return -1;
		if (off < p->len[i]) {
			if (off + n > p->len[i]) {
				count(2);
				return -1;
			}
			return bpf_probe_read_user(dst, n, (void *)(p->base[i] + off));
		}
		off -= p->len[i];
	}
	return -1;
}

static __always_inline bool valid(struct header *h)
{
	return (h->endian == 'l' || h->endian == 'B') && h->version == 1 && h->msg_type >= 1 &&
	       h->msg_type <= 4 && h->flags < 8;
}

static __always_inline int read_header(struct pending *p, u64 at, struct header *h)
{
	u8 b[16];
	if (read_at(p, at, b, 16))
		return -1;
	h->endian = b[0];
	h->msg_type = b[1];
	h->flags = b[2];
	h->version = b[3];
	if (!valid(h))
		return -1;
	h->body_len = read_u32(b + 4, h->endian);
	h->serial = read_u32(b + 8, h->endian);
	h->fields_len = read_u32(b + 12, h->endian);
	if (h->fields_len > (1 << 26) || h->body_len > (1 << 27))
		return -1;
	return 0;
}

struct fields_ctx {
	struct pending *p;
	u64 pos;
	u64 end;
	u32 found;
	u8 endian;
};

/* One header field: Its code, its signature's length (1 for every standard
 * field), the signature's one character and its nul, then the value. */
static long field(u32 i, struct fields_ctx *c)
{
	u64 pos = (c->pos + 7) & ~7ULL;
	if (pos + 8 > c->end)
		return 1;
	u8 f[8];
	if (read_at(c->p, pos, f, 8) || f[1] != 1)
		return 1;
	u8 code = f[0];
	u8 sig = f[2];
	u64 value = pos + 4;
	if (sig == 'u') {
		if (code == 5) {
			c->found = read_u32(f + 4, c->endian);
			return 1;
		}
		c->pos = value + 4;
	} else if (sig == 's' || sig == 'o') {
		c->pos = value + 4 + read_u32(f + 4, c->endian) + 1;
	} else if (sig == 'g') {
		c->pos = value + 1 + f[4] + 1;
	} else {
		return 1;
	}
	return 0;
}

/* The REPLY_SERIAL field (code 5, signature "u") of a reply or an error. */
static __always_inline u32 reply_serial_of(struct pending *p, u64 at, struct header *h)
{
	struct fields_ctx c = {
		.p = p, .pos = at + 16, .end = at + 16 + h->fields_len, .endian = h->endian,
	};
	bpf_loop(MAX_FIELDS, field, &c, 0);
	return c.found;
}

struct scan_ctx {
	/* One byte more than is read, so that b[j + 1] is in bounds. */
	u8 b[SCAN + 1];
	u32 n;
	s32 last;
};

static long scan(u32 i, struct scan_ctx *c)
{
	/* SCAN is a power of two: The mask is what the verifier reads as the
	 * index's bound. */
	u32 j = i & (SCAN - 1);
	if (j + 1 >= c->n)
		return 1;
	if (c->b[j] == '\r' && c->b[j + 1] == '\n')
		c->last = j + 2;
	return 0;
}

/* Where the messages start after the authentication lines: After the last
 * "\r\n" in the first bytes, or at the first byte, if a header is there. */
static __always_inline int find_start(struct pending *p, u64 moved, u64 *found)
{
	struct header h;
	if (!read_header(p, 0, &h)) {
		*found = 0;
		return 0;
	}
	struct scan_ctx c = { .last = -1 };
	u32 n = moved < SCAN ? moved : SCAN;
	n &= 0xff;
	if (n > SCAN)
		n = SCAN;
	if (n < 2 || read_at(p, 0, c.b, n))
		return -1;
	c.n = n;
	bpf_loop(SCAN, scan, &c, 0);
	if (c.last < 0)
		return -1;
	if ((u64)c.last == moved || !read_header(p, c.last, &h)) {
		*found = c.last;
		return 0;
	}
	return -1;
}

struct walk_ctx {
	struct pending *p;
	struct stream *s;
	u64 start;
	u64 moved;
	u64 now;
	u64 cgroup;
	u64 peer;
	u32 tgid;
	u32 direction;
};

/* One message that starts in the bytes moved. */
static long message(u32 i, struct walk_ctx *c)
{
	struct stream *s = c->s;
	u64 next = s->next_header;
	if (next >= c->start + c->moved)
		return 1;
	if (next < c->start) {
		s->synced = 0;
		return 1;
	}
	struct header h;
	if (read_header(c->p, next - c->start, &h)) {
		count(1);
		s->synced = 0;
		struct event *lost = bpf_ringbuf_reserve(&events, sizeof(*lost), 0);
		if (!lost) {
			count(0);
			return 1;
		}
		__builtin_memset(lost, 0, sizeof(*lost));
		lost->kind = KIND_LOST;
		lost->at_ns = c->now;
		lost->sock = c->p->sock;
		lost->peer = c->peer;
		lost->tgid = c->tgid;
		lost->bus = c->p->bus;
		lost->direction = c->direction;
		lost->offset = next;
		lost->begun_ns = c->p->begun_ns;
		bpf_ringbuf_submit(lost, 0);
		return 1;
	}
	u64 header_end = (16 + (u64)h.fields_len + 7) & ~7ULL;
	u32 reply = 0;
	if ((h.msg_type == 2 || h.msg_type == 3) && next + header_end <= c->start + c->moved)
		reply = reply_serial_of(c->p, next - c->start, &h);
	struct event *e = bpf_ringbuf_reserve(&events, sizeof(*e), 0);
	if (e) {
		e->kind = KIND_MESSAGE;
		e->direction = c->direction;
		e->at_ns = c->now;
		e->sock = c->p->sock;
		e->peer = c->peer;
		e->cgroup = c->cgroup;
		e->tgid = c->tgid;
		e->bus = c->p->bus;
		e->offset = next;
		e->serial = h.serial;
		e->reply_serial = reply;
		e->msg_type = h.msg_type;
		e->flags = h.flags;
		e->length = header_end + h.body_len;
		e->begun_ns = c->p->begun_ns;
		bpf_ringbuf_submit(e, 0);
	} else {
		count(0);
	}
	s->next_header = next + header_end + h.body_len;
	return 0;
}

static __always_inline void walk(struct pending *p, u32 direction, u64 moved)
{
	struct stream_key key = { .sock = p->sock, .direction = direction };
	struct stream *s = bpf_map_lookup_elem(&streams, &key);
	if (!s) {
		struct stream fresh = {};
		bpf_map_update_elem(&streams, &key, &fresh, BPF_ANY);
		s = bpf_map_lookup_elem(&streams, &key);
		if (!s)
			return;
	}
	u64 start = s->total;
	s->total = start + moved;
	if (!s->synced) {
		u64 at;
		if (find_start(p, moved, &at))
			return;
		s->synced = 1;
		s->next_header = start + at;
	}
	struct unix_sock *us = (struct unix_sock *)p->sock;
	struct walk_ctx c = {
		.p = p,
		.s = s,
		.start = start,
		.moved = moved,
		.now = bpf_ktime_get_ns(),
		.cgroup = bpf_get_current_cgroup_id(),
		.peer = (u64)BPF_CORE_READ(us, peer),
		.tgid = bpf_get_current_pid_tgid() >> 32,
		.direction = direction,
	};
	bpf_loop(MAX_MESSAGES, message, &c, 0);
}

static __always_inline void remember(struct socket *sock, struct msghdr *msg)
{
	struct sock *sk = BPF_CORE_READ(sock, sk);
	if (!sk)
		return;
	u32 bus = bus_of(sk);
	if (!bus)
		return;
	struct pending p = { .sock = (u64)sk, .bus = bus, .begun_ns = bpf_ktime_get_ns() };
	u8 type = BPF_CORE_READ(msg, msg_iter.iter_type);
	u64 offset = BPF_CORE_READ(msg, msg_iter.iov_offset);
	if (type == bpf_core_enum_value(enum iter_type, ITER_UBUF)) {
		p.base[0] = (u64)BPF_CORE_READ(msg, msg_iter.ubuf) + offset;
		p.len[0] = BPF_CORE_READ(msg, msg_iter.count);
		p.segs = 1;
	} else if (type == bpf_core_enum_value(enum iter_type, ITER_IOVEC)) {
		const struct iovec *iov = BPF_CORE_READ(msg, msg_iter.__iov);
		u64 segs = BPF_CORE_READ(msg, msg_iter.nr_segs);
		for (int i = 0; i < MAX_SEGS; i++) {
			if (i >= segs)
				break;
			struct iovec v;
			if (bpf_probe_read_kernel(&v, sizeof(v), &iov[i]))
				break;
			u64 skip = i == 0 ? offset : 0;
			p.base[i] = (u64)v.iov_base + skip;
			p.len[i] = v.iov_len - skip;
			p.segs = i + 1;
		}
	} else {
		return;
	}
	u64 tid = bpf_get_current_pid_tgid();
	bpf_map_update_elem(&pendings, &tid, &p, BPF_ANY);
}

static __always_inline void report(u32 direction, int ret)
{
	u64 tid = bpf_get_current_pid_tgid();
	struct pending *p = bpf_map_lookup_elem(&pendings, &tid);
	if (!p)
		return;
	if (ret > 0)
		walk(p, direction, ret);
	bpf_map_delete_elem(&pendings, &tid);
}

SEC("fentry/unix_stream_sendmsg")
int BPF_PROG(send_entry, struct socket *sock, struct msghdr *msg, size_t len)
{
	remember(sock, msg);
	return 0;
}

SEC("fexit/unix_stream_sendmsg")
int BPF_PROG(send_exit, struct socket *sock, struct msghdr *msg, size_t len, int ret)
{
	report(SEND, ret);
	return 0;
}

SEC("fentry/unix_stream_recvmsg")
int BPF_PROG(recv_entry, struct socket *sock, struct msghdr *msg, size_t size, int flags)
{
	remember(sock, msg);
	return 0;
}

SEC("fexit/unix_stream_recvmsg")
int BPF_PROG(recv_exit, struct socket *sock, struct msghdr *msg, size_t size, int flags, int ret)
{
	report(RECV, ret);
	return 0;
}

/* A connection to a bus refused for a cgroup and those under it. The program
 * before this one in the chain may already have refused it, and that answer
 * stands. */
SEC("lsm/unix_stream_connect")
int BPF_PROG(refuse, struct sock *sock, struct sock *other, struct sock *newsk, int ret)
{
	if (ret)
		return ret;
	u32 bus = bus_of(other);
	if (!bus)
		return 0;
	for (int level = 0; level < 16; level++) {
		u64 cgroup = bpf_get_current_ancestor_cgroup_id(level);
		if (!cgroup)
			break;
		struct refuse_key key = { .cgroup = cgroup, .bus = bus };
		if (bpf_map_lookup_elem(&refusals, &key)) {
			struct event *e = bpf_ringbuf_reserve(&events, sizeof(*e), 0);
			if (e) {
				__builtin_memset(e, 0, sizeof(*e));
				e->kind = KIND_REFUSED;
				e->at_ns = bpf_ktime_get_ns();
				e->cgroup = bpf_get_current_cgroup_id();
				e->tgid = bpf_get_current_pid_tgid() >> 32;
				e->bus = bus;
				e->sock = (u64)sock;
				bpf_ringbuf_submit(e, 0);
			} else {
				count(0);
			}
			return -EPERM;
		}
	}
	return 0;
}
