use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::thread;

use serde_json::{Value, json};

use crate::procfs;
use crate::protocol::linux_bytes;

use super::contract::{Class, SourceContext};
use super::process::namespace_id;
use super::{MAX_SOCKET_STATE, SOCKET_SCAN_INTERVAL};

pub(super) struct SocketState {
    pub(super) value: Value,
}
pub(super) fn read_socket_states() -> io::Result<BTreeMap<String, SocketState>> {
    let mut states = BTreeMap::new();
    for (path, protocol, ipv6) in [
        ("/proc/net/tcp", "tcp", false),
        ("/proc/net/tcp6", "tcp", true),
        ("/proc/net/udp", "udp", false),
        ("/proc/net/udp6", "udp", true),
    ] {
        let bytes = fs::read(path)?;
        read_inet_states(&bytes, protocol, ipv6, &mut states)?;
    }
    let bytes = fs::read("/proc/net/unix")?;
    for line in bytes
        .split(|byte| *byte == b'\n')
        .skip(1)
        .filter(|line| !line.is_empty())
    {
        if let Some(socket) = procfs::parse_unix_socket(line) {
            let key = format!("unix:{}", socket.inode);
            states.insert(
                key.clone(),
                SocketState {
                    value: json!({
                        "network_namespace_id":namespace_id(Path::new("/proc/self/ns/net")),
                        "inode":socket.inode,
                        "protocol":"unix",
                        "family":"unix",
                        "state":format!("{:02x}", socket.state),
                        "socket_type":socket.socket_type,
                        "flags":socket.flags,
                        "path":socket.path.map(linux_bytes),
                        "listening":socket.listening(),
                    }),
                },
            );
        }
    }
    while states.len() > MAX_SOCKET_STATE {
        states.pop_last();
    }
    Ok(states)
}

fn read_inet_states(
    bytes: &[u8],
    protocol: &str,
    ipv6: bool,
    states: &mut BTreeMap<String, SocketState>,
) -> io::Result<()> {
    for line in bytes
        .split(|byte| *byte == b'\n')
        .skip(1)
        .filter(|line| !line.is_empty())
    {
        let socket = procfs::parse_inet_socket(line, ipv6)?;
        let key = if socket.inode == 0 {
            format!("{protocol}:{ipv6}:0:{}:{}", socket.local, socket.remote)
        } else {
            format!("{protocol}:{ipv6}:{}", socket.inode)
        };
        states.insert(
            key,
            SocketState {
                value: json!({
                    "network_namespace_id":namespace_id(Path::new("/proc/self/ns/net")),
                    "inode":socket.inode,
                    "protocol":protocol,
                    "family":if ipv6 {"ipv6"} else {"ipv4"},
                    "local_address":socket.local.ip().to_string(),
                    "local_port":socket.local.port(),
                    "remote_address":socket.remote.ip().to_string(),
                    "remote_port":socket.remote.port(),
                    "state":procfs::socket_state(protocol, socket.state),
                    "uid":socket.uid,
                }),
            },
        );
    }
    Ok(())
}

pub(super) fn socket_worker(context: SourceContext, initial: BTreeMap<String, SocketState>) {
    let mut previous = initial;
    while !context.stopped() {
        thread::sleep(SOCKET_SCAN_INTERVAL);
        if context.stopped() {
            break;
        }
        let current = match read_socket_states() {
            Ok(states) => states,
            Err(error) => {
                context.provider_stopped(Class::Sockets, "procfs", &error.to_string());
                break;
            }
        };
        emit_changes(&context, &previous, &current);
        previous = current;
    }
}

fn emit_changes(
    context: &SourceContext,
    previous: &BTreeMap<String, SocketState>,
    current: &BTreeMap<String, SocketState>,
) {
    for (key, state) in current {
        if !previous.contains_key(key) {
            context.event(
                Class::Sockets,
                "procfs",
                "socket_observed",
                state.value.clone(),
                "sampled",
            );
        }
    }
    for key in previous.keys().filter(|key| !current.contains_key(*key)) {
        context.event(
            Class::Sockets,
            "procfs",
            "socket_disappeared",
            json!({"identity":key}),
            "sampled",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::Coordinator;

    fn tcp4_states(rows: &[&[u8]]) -> BTreeMap<String, SocketState> {
        let bytes = [b"header\n".as_slice()]
            .into_iter()
            .chain(rows.iter().copied())
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        let mut states = BTreeMap::new();
        read_inet_states(&bytes, "tcp", false, &mut states).unwrap();
        states
    }

    #[test]
    fn time_wait_socket_disappears_independently_of_other_zero_inode_sockets() {
        let kept = b"0: 0100007F:0100 0200007F:0200 06 0:0 00:0 0 0 0 0\n";
        for (removed, identity) in [
            (
                b"1: 0100007F:0101 0200007F:0200 06 0:0 00:0 0 0 0 0\n",
                "tcp:false:0:127.0.0.1:257:127.0.0.2:512",
            ),
            (
                b"1: 0100007F:0100 0200007F:0201 06 0:0 00:0 0 0 0 0\n",
                "tcp:false:0:127.0.0.1:256:127.0.0.2:513",
            ),
        ] {
            let previous = tcp4_states(&[kept, removed]);
            assert_eq!(previous.len(), 2);
            assert!(
                previous
                    .values()
                    .all(|state| state.value["state"] == "time_wait")
            );
            let current = tcp4_states(&[kept]);

            let (coordinator, context) = Coordinator::new(false);
            emit_changes(&context, &previous, &current);
            let events = coordinator
                .receiver
                .try_iter()
                .map(|record| record.value)
                .collect::<Vec<_>>();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0]["event"], "socket_disappeared");
            assert_eq!(events[0]["data"], json!({"identity":identity}));
        }
    }

    #[test]
    fn nonzero_inode_socket_keeps_its_disappearance_identity() {
        let previous = tcp4_states(&[b"0: 0100007F:0100 0200007F:0200 01 0:0 00:0 0 0 0 42\n"]);
        let (coordinator, context) = Coordinator::new(false);
        emit_changes(&context, &previous, &BTreeMap::new());
        let record = coordinator.receiver.try_recv().unwrap().value;
        assert_eq!(record["event"], "socket_disappeared");
        assert_eq!(record["data"], json!({"identity":"tcp:false:42"}));
    }
}
