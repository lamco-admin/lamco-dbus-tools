//! Measures what attaching a monitor costs the calls it watches.
//! One binary, four roles, each run as its own process:
//!   svc ADDR                      owns com.example.Svc and echoes
//!   call ADDR N BYTES             N echo calls of BYTES payload; prints round trip percentiles
//!   load ADDR RATE BYTES SECS     broadcast signals at RATE per second
//!   mon ADDR all|narrow [SLOWMS]  becomes a monitor, stamps and drops; prints a count on SIGTERM-less exit
use std::time::{Duration, Instant};
use futures_util::TryStreamExt;
use zbus::{MatchRule, MessageStream, connection, fdo::MonitoringProxy, interface};

struct Svc;
#[interface(name = "com.example.Svc")]
impl Svc {
    async fn echo(&self, data: Vec<u8>) -> u32 {
        u32::try_from(data.len()).unwrap_or(u32::MAX)
    }
}

fn pct(v: &[f64], p: f64) -> f64 {
    v[((v.len() - 1) as f64 * p) as usize]
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> zbus::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let addr = a[2].as_str();
    match a[1].as_str() {
        "svc" => {
            let _c = connection::Builder::address(addr).name("com.example.Svc").serve_at("/svc", Svc).build().await?;
            println!("svc ready");
            std::future::pending::<()>().await;
        }
        "call" => {
            let n: usize = a[3].parse().unwrap();
            let bytes: usize = a[4].parse().unwrap();
            let c = connection::Builder::address(addr).build().await?;
            let payload = vec![7u8; bytes];
            for _ in 0..200 {
                c.call_method(Some("com.example.Svc"), "/svc", Some("com.example.Svc"), "Echo", &(&payload[..],)).await?;
            }
            let mut v = Vec::with_capacity(n);
            for _ in 0..n {
                let s = Instant::now();
                c.call_method(Some("com.example.Svc"), "/svc", Some("com.example.Svc"), "Echo", &(&payload[..],)).await?;
                v.push(s.elapsed().as_secs_f64() * 1e6);
            }
            v.sort_by(|x, y| x.partial_cmp(y).unwrap());
            let mean = v.iter().sum::<f64>() / v.len() as f64;
            println!("{{\"n\":{},\"bytes\":{},\"mean\":{:.1},\"p50\":{:.1},\"p90\":{:.1},\"p99\":{:.1},\"max\":{:.1}}}",
                v.len(), bytes, mean, pct(&v, 0.5), pct(&v, 0.9), pct(&v, 0.99), pct(&v, 1.0));
        }
        "load" => {
            let rate: u64 = a[3].parse().unwrap();
            let bytes: usize = a[4].parse().unwrap();
            let secs: u64 = a[5].parse().unwrap();
            let c = connection::Builder::address(addr).build().await?;
            let payload = vec![7u8; bytes];
            let start = Instant::now();
            let gap = Duration::from_nanos(1_000_000_000 / rate);
            let mut sent = 0u64;
            while start.elapsed() < Duration::from_secs(secs) {
                c.emit_signal(None::<&str>, "/load", "com.example.Load", "Tick", &(&payload[..],)).await?;
                sent += 1;
                let due = gap * u32::try_from(sent).unwrap_or(u32::MAX);
                if let Some(wait) = due.checked_sub(start.elapsed()) {
                    tokio::time::sleep(wait).await;
                }
            }
            println!("{{\"sent\":{sent},\"secs\":{:.2}}}", start.elapsed().as_secs_f64());
        }
        "mon" => {
            let slow: u64 = a.get(4).map_or(0, |s| s.parse().unwrap());
            let c = connection::Builder::address(addr).max_queued(std::num::NonZero::new(4096).unwrap()).build().await?;
            let rules: Vec<MatchRule<'_>> = if a[3] == "narrow" {
                vec![MatchRule::builder().interface("com.example.Nothing").build()?]
            } else {
                vec![]
            };
            MonitoringProxy::new(&c).await?.become_monitor(&rules, 0).await?;
            let mut stream = MessageStream::from(&c);
            stream.set_max_queued(std::num::NonZero::new(4096).unwrap());
            println!("mon ready");
            let mut n = 0u64;
            let mut bytes = 0u64;
            loop {
                match stream.try_next().await {
                    Ok(Some(m)) => {
                        let _stamp = Instant::now();
                        n += 1;
                        bytes += m.data().bytes().len() as u64;
                        if slow > 0 { tokio::time::sleep(Duration::from_millis(slow)).await; }
                        if n % 20000 == 0 { eprintln!("mon {n} messages {bytes} bytes"); }
                    }
                    Ok(None) => { println!("mon stream ended after {n} messages {bytes} bytes"); break; }
                    Err(e) => { println!("mon error after {n} messages {bytes} bytes: {e}"); break; }
                }
            }
        }
        "probe" => {
            // probe ADDR DEST IFACE|- MEMBER : one call with a 4 byte payload to /svc; prints OK or the error name
            let c = connection::Builder::address(addr).build().await?;
            let iface = if a[4] == "-" { None } else { Some(a[4].as_str()) };
            let payload = vec![7u8; 4];
            match c.call_method(Some(a[3].as_str()), "/svc", iface, a[5].as_str(), &(&payload[..],)).await {
                Ok(_) => println!("OK"),
                Err(zbus::Error::MethodError(name, msg, _)) => println!("ERR {name} {}", msg.unwrap_or_default()),
                Err(e) => println!("ERR other {e}"),
            }
        }
        "own" => {
            // own ADDR NAME : RequestName; prints the reply or the error name
            let c = connection::Builder::address(addr).build().await?;
            match c.request_name(a[3].as_str()).await {
                Ok(()) => println!("OK"),
                Err(zbus::Error::MethodError(name, msg, _)) => println!("ERR {name} {}", msg.unwrap_or_default()),
                Err(zbus::Error::FDO(e)) => println!("ERR fdo {e}"),
                Err(e) => println!("ERR other {e}"),
            }
        }
        "names" => {
            // names ADDR|env : ListNames through whatever the address reaches
            let c = if addr == "env" { zbus::Connection::session().await? } else { connection::Builder::address(addr).build().await? };
            let p = zbus::fdo::DBusProxy::new(&c).await?;
            let mut names: Vec<String> = p.list_names().await?.into_iter().map(|n| n.to_string()).collect();
            names.sort();
            let wk: Vec<&String> = names.iter().filter(|n| !n.starts_with(':')).collect();
            println!("unique_name {:?}", c.unique_name().map(|n| n.to_string()));
            println!("names_total {} well_known {}", names.len(), wk.len());
            for n in wk { println!("  {n}"); }
        }
        _ => panic!("role"),
    }
    Ok(())
}
