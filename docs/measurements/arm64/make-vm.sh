#!/bin/bash
# Makes and starts an emulated arm64 test VM on this host from a cloud image:
# A directory under /var/tmp/armtest, a qcow2 layered on the image, UEFI
# variables, a cloud-init seed giving user the given keys and passwordless
# sudo, and qemu-system-aarch64 (TCG) as a transient systemd unit with
# user-mode networking and ssh forwarded to the given port.
# usage: make-vm.sh NAME IMAGE-URL SSH-PORT PACKAGES KEYFILE
set -eu
NAME=$1 URL=$2 PORT=$3 PKGS=$4 KEYS=$5
D=/var/tmp/armtest/$NAME
mkdir -p $D && cd $D
[ -f base.img ] || curl -sfL -o base.img "$URL"
qemu-img create -q -f qcow2 -F qcow2 -b base.img disk.qcow2 20G 2>/dev/null || qemu-img create -q -f qcow2 -F raw -b base.img disk.qcow2 20G
truncate -s 64M vars.fd
cat > user-data <<UD
#cloud-config
hostname: $NAME
users:
  - name: user
    shell: /bin/bash
    sudo: ALL=(ALL) NOPASSWD:ALL
    ssh_authorized_keys:
$(sed 's/^/      - /' $KEYS)
packages: [$PKGS]
package_update: false
UD
printf 'instance-id: %s\nlocal-hostname: %s\n' $NAME $NAME > meta-data
genisoimage -quiet -output seed.iso -volid cidata -joliet -rock user-data meta-data
systemd-run --unit=armtest-$NAME --collect \
  /usr/bin/qemu-system-aarch64 -name $NAME -accel tcg,thread=multi -machine virt,gic-version=3 -cpu cortex-a72 \
  -smp 8 -m 4096 \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/kvm/edk2-aarch64-code.fd \
  -drive if=pflash,format=raw,file=$D/vars.fd \
  -drive if=virtio,format=qcow2,file=$D/disk.qcow2 \
  -drive if=virtio,format=raw,file=$D/seed.iso,readonly=on \
  -netdev user,id=n0,hostfwd=tcp::$PORT-:22 -device virtio-net-pci,netdev=n0 \
  -display none -serial file:$D/console.log
echo "started armtest-$NAME, ssh on port $PORT"
