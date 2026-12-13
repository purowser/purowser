//! The session's own certificate authority (D-14): created once per profile, kept in its directory (never in a
//! system trust store), and trusted only by that session's pages. Leaves are minted per host on first use.

use std::collections::VecDeque;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

const CERT_FILE: &str = "ca.der";
const KEY_FILE: &str = "ca.key";

pub struct Ca {
    issuer: Issuer<'static, KeyPair>,
    der: CertificateDer<'static>,
    leaves: Mutex<LeafCache>,
}

// Both protocol offers leave with the certificate. A live connection owns its own Arc.
const MAX_HOSTS: usize = 256;
const MAX_MATERIAL: usize = 1 << 20;
const VALID_DAYS: i64 = 390;

#[derive(Default)]
struct LeafCache {
    hosts: VecDeque<Leaf>,
    /// Host names and encoded chains and keys. The host count bounds the TLS configurations.
    bytes: usize,
}

struct Leaf {
    host: String,
    day: i64,
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
    configs: [Option<Arc<ServerConfig>>; 2],
}

impl Leaf {
    fn bytes(&self) -> usize {
        self.host.len()
            + self.chain.iter().map(|c| c.len()).sum::<usize>()
            + self.key.secret_der().len()
    }
}

/// Fixed, so a CA re-loaded from its key signs leaves that chain to the certificate stored on first creation
/// (same subject, same key).
fn ca_params() -> CertificateParams {
    let mut p = CertificateParams::default();
    p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    p.distinguished_name
        .push(DnType::CommonName, "Purowser Session CA");
    p.distinguished_name
        .push(DnType::OrganizationName, "Purowser");
    p.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    p.not_before = rcgen::date_time_ymd(2024, 1, 1);
    p.not_after = rcgen::date_time_ymd(2049, 1, 1);
    p
}

fn other(e: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(e.to_string())
}

impl Ca {
    /// Loads the CA from `dir`, creating it (key file 0600) the first time.
    pub fn load_or_create(dir: &Path) -> std::io::Result<Ca> {
        let (cert_path, key_path) = (dir.join(CERT_FILE), dir.join(KEY_FILE));
        if let (Ok(der), Ok(key_der)) = (std::fs::read(&cert_path), std::fs::read(&key_path)) {
            let key = KeyPair::try_from(key_der.as_slice()).map_err(other)?;
            return Ok(Self::new(key, CertificateDer::from(der)));
        }
        std::fs::create_dir_all(dir)?;
        let key = KeyPair::generate().map_err(other)?;
        let der = ca_params().self_signed(&key).map_err(other)?.der().clone();
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&key_path)?;
        f.write_all(&key.serialize_der())?;
        std::fs::write(&cert_path, &der)?;
        Ok(Self::new(key, der))
    }

    fn new(key: KeyPair, der: CertificateDer<'static>) -> Ca {
        Ca {
            issuer: Issuer::new(ca_params(), key),
            der,
            leaves: Default::default(),
        }
    }

    /// The CA certificate (DER) the session's pages trust.
    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// Offer HTTP/2 only when the upstream server speaks it.
    pub fn server_config(&self, host: &str, h2: bool) -> Result<Arc<ServerConfig>, String> {
        self.with_leaf(host, |leaf| {
            let cached = &mut leaf.configs[usize::from(h2)];
            if let Some(config) = cached {
                return Ok(config.clone());
            }
            let mut config = ServerConfig::builder_with_provider(crate::provider())
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_no_client_auth()
                .with_single_cert(leaf.chain.clone(), leaf.key.clone_key())
                .map_err(|e| e.to_string())?;
            config.alpn_protocols = if h2 {
                vec![b"h2".to_vec(), b"http/1.1".to_vec()]
            } else {
                vec![b"http/1.1".to_vec()]
            };
            Ok(cached.insert(Arc::new(config)).clone())
        })
    }

    /// The chain presented for `host` (leaf, then the session CA), DER.
    pub fn chain(&self, host: &str) -> Result<Vec<Vec<u8>>, String> {
        self.with_leaf(host, |leaf| {
            Ok(leaf.chain.iter().map(|c| c.to_vec()).collect())
        })
    }

    fn with_leaf<T>(
        &self,
        host: &str,
        use_leaf: impl FnOnce(&mut Leaf) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut cache = self.leaves.lock().unwrap();
        let day = today();
        if let Some(i) = cache.hosts.iter().rposition(|l| l.host == host) {
            let mut leaf = cache.hosts.remove(i).unwrap();
            if (leaf.day - 1..leaf.day + VALID_DAYS).contains(&day) {
                let result = use_leaf(&mut leaf);
                cache.hosts.push_back(leaf);
                return result;
            }
            cache.bytes -= leaf.bytes();
        }
        let (chain, key) = self.leaf(host).map_err(|e| e.to_string())?;
        let mut leaf = Leaf {
            host: host.to_owned(),
            day,
            chain,
            key,
            configs: [None, None],
        };
        let result = use_leaf(&mut leaf)?;
        let bytes = leaf.bytes();
        if bytes <= MAX_MATERIAL {
            while cache.hosts.len() >= MAX_HOSTS || cache.bytes + bytes > MAX_MATERIAL {
                cache.bytes -= cache.hosts.pop_front().unwrap().bytes();
            }
            cache.bytes += bytes;
            cache.hosts.push_back(leaf);
        }
        Ok(result)
    }

    fn leaf(
        &self,
        host: &str,
    ) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), rcgen::Error> {
        let mut p = CertificateParams::new(vec![host.to_string()])?;
        p.distinguished_name.push(DnType::CommonName, host);
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        p.use_authority_key_identifier_extension = true;
        // Within the validity limits platforms apply to TLS server certificates (≤ 398 days).
        let (y, m, d) = civil_today(-1);
        p.not_before = rcgen::date_time_ymd(y, m, d);
        let (y, m, d) = civil_today(VALID_DAYS);
        p.not_after = rcgen::date_time_ymd(y, m, d);
        let key = KeyPair::generate()?;
        let cert = p.signed_by(&key, &self.issuer)?;
        Ok((
            vec![cert.der().clone(), self.der.clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        ))
    }
}

/// Today plus `offset` days (UTC) as (year, month, day).
fn civil_today(offset: i64) -> (i32, u8, u8) {
    civil_from_days(today() + offset)
}

fn today() -> i64 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    secs.div_euclid(86_400)
}

/// Days since 1970-01-01 → (year, month, day), proleptic Gregorian (H. Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i32, u8, u8) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((if m <= 2 { y + 1 } else { y }) as i32, m as u8, d as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(20_515), (2026, 3, 3));
    }

    #[test]
    fn a_busy_session_evicts_cold_hosts_without_invalidating_live_connections() {
        let key = KeyPair::generate().unwrap();
        let der = ca_params().self_signed(&key).unwrap().der().clone();
        let ca = Ca::new(key, der);
        let old = ca.server_config("cold.test", true).unwrap();
        let old_chain = ca.chain("cold.test").unwrap();
        let hot = ca.server_config("hot.test", false).unwrap();
        let hot_chain = ca.chain("hot.test").unwrap();
        for i in 0..1024 {
            ca.server_config(&format!("site{i}.test"), i % 2 == 0)
                .unwrap();
            assert!(Arc::ptr_eq(
                &hot,
                &ca.server_config("hot.test", false).unwrap()
            ));
        }
        assert_eq!(ca.chain("hot.test").unwrap(), hot_chain);
        {
            let mut cache = ca.leaves.lock().unwrap();
            assert_eq!(cache.hosts.len(), MAX_HOSTS);
            assert!(cache.bytes <= MAX_MATERIAL);
            cache.hosts.back_mut().unwrap().day -= VALID_DAYS;
        }
        assert_ne!(ca.chain("hot.test").unwrap(), hot_chain);
        assert_eq!(old.alpn_protocols[0], b"h2");
        assert!(!Arc::ptr_eq(
            &old,
            &ca.server_config("cold.test", true).unwrap()
        ));
        assert_ne!(ca.chain("cold.test").unwrap(), old_chain);
    }

    #[test]
    fn reloaded_ca_signs_leaves_that_chain_to_the_stored_certificate() {
        let dir = std::env::temp_dir().join(format!("pw-net-ca-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = Ca::load_or_create(&dir).unwrap();
        let again = Ca::load_or_create(&dir).unwrap();
        assert_eq!(first.der(), again.der(), "same certificate after reload");
        let mode = std::fs::metadata(dir.join(KEY_FILE)).unwrap();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode.permissions()) & 0o777,
            0o600
        );
        // A leaf from the reloaded CA verifies against the stored CA certificate.
        let (chain, _) = again.leaf("example.test").unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(CertificateDer::from(first.der().to_vec()))
            .unwrap();
        use rustls::client::danger::ServerCertVerifier as _;
        let verifier = rustls::client::WebPkiServerVerifier::builder_with_provider(
            Arc::new(roots),
            crate::provider(),
        )
        .build()
        .unwrap();
        let name = rustls::pki_types::ServerName::try_from("example.test").unwrap();
        verifier
            .verify_server_cert(
                &chain[0],
                &chain[1..],
                &name,
                &[],
                rustls::pki_types::UnixTime::now(),
            )
            .expect("leaf chains to the stored CA");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
