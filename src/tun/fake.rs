//! IPv4 DNS synthesis. A live flow retains its name lease until the flow exits.
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use hickory_proto::{
    op::{Message, MessageType, OpCode, ResponseCode},
    rr::{
        DNSClass, Name, RData, Record, RecordType,
        rdata::{A, PTR},
    },
};

const BASE: u32 = 0xc6120000;
const SIZE: u32 = 1 << 17;
const TTL: u32 = 60;
const RETENTION: Duration = Duration::from_secs(600);

pub(super) fn contains(ip: IpAddr) -> bool {
    matches!(ip.to_canonical(), IpAddr::V4(v4) if u32::from(v4).wrapping_sub(BASE) < SIZE)
}

struct Lease {
    name: Arc<str>,
    until: Instant,
}

pub(super) struct Pool {
    interface: Ipv4Addr,
    next: u32,
    by_name: HashMap<String, Ipv4Addr>,
    leases: HashMap<Ipv4Addr, Lease>,
}

impl Pool {
    pub fn new(interface: Ipv4Addr) -> Self {
        Self {
            interface,
            next: rand::random_range(1..SIZE - 1),
            by_name: HashMap::new(),
            leases: HashMap::new(),
        }
    }

    fn allocate(&mut self, name: &str, now: Instant) -> Option<Ipv4Addr> {
        if let Some(&ip) = self.by_name.get(name) {
            self.leases.get_mut(&ip)?.until = now + RETENTION;
            return Some(ip);
        }
        for _ in 1..SIZE - 1 {
            let ip = Ipv4Addr::from(BASE + self.next);
            self.next = self.next % (SIZE - 2) + 1;
            if ip == self.interface {
                continue;
            }
            if let Some(old) = self.leases.get(&ip) {
                if old.until > now || Arc::strong_count(&old.name) > 1 {
                    continue;
                }
                self.by_name.remove(old.name.as_ref());
            }
            self.by_name.insert(name.to_owned(), ip);
            self.leases.insert(
                ip,
                Lease {
                    name: Arc::from(name),
                    until: now + RETENTION,
                },
            );
            return Some(ip);
        }
        None
    }

    pub fn lookup(&self, ip: IpAddr) -> Option<Arc<str>> {
        let IpAddr::V4(ip) = ip else { return None };
        let lease = self.leases.get(&ip)?;
        (lease.until > Instant::now() || Arc::strong_count(&lease.name) > 1)
            .then(|| lease.name.clone())
    }

    pub fn answer(&mut self, data: &[u8]) -> Result<Option<Vec<u8>>> {
        let request = Message::from_vec(data)?;
        ensure!(
            request.message_type() == MessageType::Query
                && request.op_code() == OpCode::Query
                && request.queries().len() == 1,
            "expected one DNS question"
        );
        let q = &request.queries()[0];
        let name = q.name();
        let host = name.to_ascii().trim_end_matches('.').to_ascii_lowercase();
        if q.query_class() != DNSClass::IN
            || name.is_localhost()
            || !host.contains('.')
            || host.ends_with(".local")
            || host.ends_with(".lan")
            || host.ends_with(".home.arpa")
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
        {
            return Ok(None);
        }
        let mut reply = Message::new();
        reply
            .set_message_type(MessageType::Response)
            .set_id(request.id())
            .set_recursion_desired(request.recursion_desired())
            .set_recursion_available(true)
            .add_query(q.clone());
        let answer = match q.query_type() {
            RecordType::A => match self.allocate(&host, Instant::now()) {
                Some(ip) => Some(RData::A(A(ip))),
                None => {
                    reply.set_response_code(ResponseCode::ServFail);
                    None
                }
            },
            RecordType::AAAA | RecordType::HTTPS | RecordType::SVCB => None,
            RecordType::PTR => {
                let Ok(net) = name.parse_arpa_name() else {
                    return Ok(None);
                };
                if net.prefix_len() != 32 || !contains(net.addr()) {
                    return Ok(None);
                }
                match self.lookup(net.addr()) {
                    Some(name) => Some(RData::PTR(PTR(Name::from_ascii(&*name)?))),
                    None => {
                        reply.set_response_code(ResponseCode::NXDomain);
                        None
                    }
                }
            }
            _ => return Ok(None),
        };
        if let Some(data) = answer {
            reply.add_answer(Record::from_rdata(name.clone(), TTL, data));
        }
        Ok(Some(reply.to_vec()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hickory_proto::op::Query;

    fn ask(pool: &mut Pool, name: &str, kind: RecordType) -> Option<Message> {
        let mut query = Message::new();
        query
            .set_id(921)
            .add_query(Query::query(Name::from_ascii(name).unwrap(), kind));
        let wire = pool.answer(&query.to_vec().unwrap()).unwrap()?;
        let reply = Message::from_vec(&wire).unwrap();
        assert_eq!(reply.id(), 921);
        assert_eq!(reply.queries(), query.queries());
        Some(reply)
    }

    #[test]
    fn active_lease_survives_expiry_then_recycles_both_indexes() {
        let mut pool = Pool::new(Ipv4Addr::from(BASE + 1));
        pool.next = 1;
        let now = Instant::now();
        let ip = pool.allocate("first.test", now).unwrap();
        assert_eq!(ip, Ipv4Addr::from(BASE + 2));
        let active = pool.lookup(ip.into()).unwrap();
        pool.next = 2;
        let later = now + RETENTION + Duration::from_secs(1);
        assert_ne!(pool.allocate("second.test", later), Some(ip));
        drop(active);
        pool.next = 2;
        assert_eq!(pool.allocate("third.test", later), Some(ip));
        assert!(!pool.by_name.contains_key("first.test"));
        assert_eq!(pool.lookup(ip.into()).as_deref(), Some("third.test"));
    }

    #[test]
    fn stable_addresses_and_reverse_queries() {
        let mut pool = Pool::new(Ipv4Addr::from(BASE + 1));
        let reply = ask(&mut pool, "One.Test.", RecordType::A).unwrap();
        let Some(RData::A(A(ip))) = reply.answers()[0].data() else {
            panic!()
        };
        assert!(contains((*ip).into()));
        ask(&mut pool, "one.test", RecordType::A).unwrap();
        assert_eq!(pool.leases.len(), 1);
        let reverse = Name::from(*ip).to_ascii();
        let ptr = ask(&mut pool, &reverse, RecordType::PTR).unwrap();
        assert_eq!(ptr.answers()[0].data().unwrap().to_string(), "one.test.");
        let missing = ask(&mut pool, "0.0.18.198.in-addr.arpa.", RecordType::PTR).unwrap();
        assert_eq!(missing.response_code(), ResponseCode::NXDomain);
    }

    #[test]
    fn suppress_hints_forward_local_names_and_reject_malformed_queries() {
        let mut pool = Pool::new(Ipv4Addr::from(BASE + 1));
        for kind in [RecordType::AAAA, RecordType::HTTPS, RecordType::SVCB] {
            let reply = ask(&mut pool, "one.test.", kind).unwrap();
            assert!(reply.answers().is_empty());
            assert_eq!(reply.response_code(), ResponseCode::NoError);
        }
        for name in ["printer.local.", "nas.lan.", "localhost.", "printer."] {
            assert!(ask(&mut pool, name, RecordType::A).is_none());
        }
        assert!(pool.answer(&[0; 12]).is_err());
        assert!(pool.leases.is_empty());
    }
}
