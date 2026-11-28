//! Only reads the installed DustCA on the robot. Demo identities are local and ephemeral.
pub(crate) use crate::tls_io::handshake;
use crate::{Config, invalid};
use rcgen::{CertificateParams, DistinguishedName, DnType, Issuer, KeyPair};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
    sync::Arc,
};
use tokio_rustls::{
    TlsAcceptor, TlsConnector,
    rustls::{
        ClientConfig, RootCertStore, ServerConfig,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    },
};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
pub(crate) struct Identity {
    names: Vec<String>,
    issuer_pem: String,
    pub cert: String,
    key: String,
    pub client_cert: String,
    pub client_key: String,
}

pub(crate) static MQTT_ACCEPTED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
pub(crate) static HTTPS_ACCEPTED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Successful firmware-side handshakes since process start, including reconnects.
pub fn accepted_handshakes() -> (u64, u64) {
    use std::sync::atomic::Ordering;
    (
        MQTT_ACCEPTED.load(Ordering::Relaxed),
        HTTPS_ACCEPTED.load(Ordering::Relaxed),
    )
}

fn read_small(path: &Path) -> io::Result<String> {
    use std::io::Read;
    let mut text = String::new();
    fs::File::open(path)?
        .take(256 * 1024 + 1)
        .read_to_string(&mut text)?;
    if text.len() > 256 * 1024 {
        return Err(invalid("TLS input too large"));
    }
    Ok(text)
}

fn names(cfg: &Config, hosts: &Path) -> io::Result<Vec<String>> {
    let mut names = BTreeSet::from([
        "localhost".to_owned(),
        cfg.mqtt_bind.ip().to_string(),
        cfg.https_bind.ip().to_string(),
    ]);
    if !cfg.demo {
        names.insert("127.000.13.37".into());
        for line in read_small(hosts)?.lines() {
            let mut words = line.split('#').next().unwrap_or("").split_whitespace();
            if words.next() == Some("127.0.13.37") {
                names.extend(words.map(str::to_owned));
            }
        }
    }
    if names.len() > 256 {
        return Err(invalid("Too many local cloud host aliases"));
    }
    Ok(names.into_iter().collect())
}

fn sign(
    names: Vec<String>,
    cn: &str,
    issuer: Option<&Issuer<'_, KeyPair>>,
) -> io::Result<(String, String)> {
    let key = KeyPair::generate().map_err(io::Error::other)?;
    let mut params = CertificateParams::new(names).map_err(io::Error::other)?;
    params.distinguished_name = DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, cn);
    let cert = match issuer {
        Some(i) => params.signed_by(&key, i),
        None => params.self_signed(&key),
    }
    .map_err(io::Error::other)?;
    Ok((cert.pem(), key.serialize_pem()))
}

pub(crate) fn load(cfg: &Config) -> io::Result<Arc<Identity>> {
    load_with(cfg, Path::new("/etc/hosts"), Path::new("/etc/ssl/valetudo"))
}

fn load_with(cfg: &Config, hosts: &Path, ca_dir: &Path) -> io::Result<Arc<Identity>> {
    let names = names(cfg, hosts)?;
    let issuer_pem = if cfg.demo {
        String::new()
    } else {
        read_small(&ca_dir.join("ca.pem"))?
    };
    let path = cfg.tls_dir.join("identity.json");
    match read_small(&path) {
        Ok(text) => {
            if let Ok(existing) = serde_json::from_str::<Identity>(&text)
                && existing.names == names
                && existing.issuer_pem == issuer_pem
                && existing.acceptor().is_ok()
            {
                return Ok(Arc::new(existing));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    let ca = if cfg.demo {
        None
    } else {
        let pem = read_small(&ca_dir.join("ca.key"))?;
        let key = PrivateKeyDer::from_pem_slice(pem.as_bytes()).map_err(io::Error::other)?;
        let key = match key {
            PrivateKeyDer::Pkcs1(rsa) => {
                use pkcs8::{PrivateKeyInfo, der::Encode};
                let info = PrivateKeyInfo::new(pkcs1::ALGORITHM_ID, rsa.secret_pkcs1_der());
                KeyPair::try_from(info.to_der().map_err(|_| invalid("Invalid RSA key"))?)
                    .map_err(io::Error::other)?
            }
            k => KeyPair::try_from(&k).map_err(io::Error::other)?,
        };
        Some(Issuer::from_ca_cert_pem(&issuer_pem, key).map_err(io::Error::other)?)
    };
    let (cert, key) = sign(names.clone(), "Local J15 firmware cloud", ca.as_ref())?;
    let (client_cert, client_key) = sign(vec![], "Local J15 firmware client", ca.as_ref())?;
    let data = Identity {
        names,
        issuer_pem,
        cert,
        key,
        client_cert,
        client_key,
    };
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&cfg.tls_dir)?;
    let tmp = cfg.tls_dir.join(format!(".identity-{}", Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = (|| {
        serde_json::to_writer(&mut file, &data)?;
        file.flush()?;
        file.sync_all()?;
        fs::rename(&tmp, &path)?;
        fs::File::open(&cfg.tls_dir)?.sync_all()
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(tmp);
        return Err(e);
    }
    Ok(Arc::new(data))
}

impl Identity {
    pub(crate) fn acceptor(&self) -> io::Result<TlsAcceptor> {
        let builder = ServerConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?;
        let leaf =
            CertificateDer::from_pem_slice(self.cert.as_bytes()).map_err(io::Error::other)?;
        crate::tls_io::CHAIN_BYTES.store(leaf.len(), std::sync::atomic::Ordering::Relaxed);
        let mut cfg = builder
            .with_no_client_auth()
            .with_single_cert(
                vec![leaf],
                PrivateKeyDer::from_pem_slice(self.key.as_bytes()).map_err(io::Error::other)?,
            )
            .map_err(io::Error::other)?;
        cfg.ticketer =
            tokio_rustls::rustls::crypto::ring::Ticketer::new().map_err(io::Error::other)?;
        cfg.session_storage = Arc::new(Sessions::default());
        Ok(TlsAcceptor::from(Arc::new(cfg)))
    }
}

pub(crate) fn simulator_connector(dir: &Path) -> io::Result<TlsConnector> {
    let identity: Identity = serde_json::from_str(&read_small(&dir.join("identity.json"))?)?;
    if !identity.issuer_pem.is_empty() {
        return Err(invalid("Simulator requires a demo identity"));
    }
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(identity.cert.as_bytes()).map_err(io::Error::other)?)
        .map_err(io::Error::other)?;
    let builder = ClientConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(io::Error::other)?;
    Ok(TlsConnector::from(Arc::new(
        builder.with_root_certificates(roots).with_no_client_auth(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::PermissionsExt, process::Command};

    #[test]
    fn production_certificates_use_installed_ca_and_match_local_sni_aliases() {
        let tmp = tempfile::tempdir().unwrap();
        let hosts = tmp.path().join("hosts");
        let ca_dir = tmp.path();
        fs::write(
            &hosts,
            "127.0.13.37 euprod.mzrobo.com api.ipify.org\n127.0.0.1 other\n",
        )
        .unwrap();
        let cfg = Config {
            demo: false,
            mqtt_bind: "127.0.13.37:8883".parse().unwrap(),
            https_bind: "127.0.13.37:443".parse().unwrap(),
            tls_dir: tmp.path().join("identities"),
        };
        // Generate a disposable CA using the traditional RSA key encoding found in embedded installations.
        assert!(
            Command::new("openssl")
                .current_dir(ca_dir)
                .args(["genrsa", "-traditional", "-out", "ca.key", "2048"])
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(
            Command::new("openssl")
                .current_dir(ca_dir)
                .args([
                    "req",
                    "-new",
                    "-x509",
                    "-key",
                    "ca.key",
                    "-subj",
                    "/CN=Test DustCA",
                    "-days",
                    "1",
                    "-out",
                    "ca.pem"
                ])
                .output()
                .unwrap()
                .status
                .success()
        );
        let identity = load_with(&cfg, &hosts, ca_dir).unwrap();
        assert!(identity.names.contains(&"euprod.mzrobo.com".to_owned()));
        assert!(!identity.names.contains(&"other".to_owned()));
        fs::write(ca_dir.join("leaf.pem"), &identity.cert).unwrap();
        let check = Command::new("openssl")
            .current_dir(ca_dir)
            .args([
                "verify",
                "-CAfile",
                "ca.pem",
                "-verify_hostname",
                "euprod.mzrobo.com",
                "leaf.pem",
            ])
            .output()
            .unwrap();
        assert!(
            check.status.success(),
            "{}",
            String::from_utf8_lossy(&check.stderr)
        );
        let second = load_with(&cfg, &hosts, ca_dir).unwrap();
        assert_eq!(identity.cert, second.cert);
        let path = cfg.tls_dir.join("identity.json");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(simulator_connector(&cfg.tls_dir).is_err());
        fs::write(&path, "incomplete").unwrap();
        let repaired = load_with(&cfg, &hosts, ca_dir).unwrap();
        assert_ne!(identity.cert, repaired.cert);
        fs::write(
            &hosts,
            (0..257)
                .map(|n| format!("127.0.13.37 host-{n}\n"))
                .collect::<String>(),
        )
        .unwrap();
        assert!(load_with(&cfg, &hosts, ca_dir).is_err());
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    #[test]
    fn cache_repairs_corrupt_or_mismatched_key_material() {
        let tmp = tempfile::tempdir().unwrap();
        let config = Config {
            mqtt_bind: "127.0.0.1:0".parse().unwrap(),
            https_bind: "127.0.0.1:0".parse().unwrap(),
            tls_dir: tmp.path().into(),
            demo: true,
        };
        let id = load(&config).unwrap();
        let path = tmp.path().join("identity.json");
        let correct = serde_json::to_value(id.as_ref()).unwrap();
        for (field, bad) in [
            ("names", serde_json::json!(["different"])),
            ("issuer_pem", serde_json::json!("different")),
            ("key", serde_json::json!("bad")),
        ] {
            let mut broken = correct.clone();
            broken[field] = bad;
            fs::write(&path, serde_json::to_vec(&broken).unwrap()).unwrap();
            assert_ne!(load(&config).unwrap().cert, id.cert);
        }
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(256 * 1024 + 1)
            .unwrap();
        assert!(load(&config).is_err());
    }
}

/// Firmware TLS 1.2 session IDs share this bounded store across both listeners.
/// Keep the Debug representation independent of the opaque session secrets.
#[derive(Default)]
struct Sessions(std::sync::Mutex<std::collections::VecDeque<(Vec<u8>, Vec<u8>)>>);
impl std::fmt::Debug for Sessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sessions")
    }
}
impl tokio_rustls::rustls::server::StoresServerSessions for Sessions {
    fn put(&self, key: Vec<u8>, value: Vec<u8>) -> bool {
        if key.len() > 256 || value.len() > 16384 {
            return false;
        }
        let mut cache = self.0.lock().unwrap();
        cache.retain(|(k, _)| k != &key);
        if cache.len() >= 32 {
            cache.pop_front();
        }
        cache.push_back((key, value));
        crate::perf::occupancy(crate::perf::Cache::TlsSessions, cache.len());
        true
    }
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    }
    fn take(&self, key: &[u8]) -> Option<Vec<u8>> {
        let mut cache = self.0.lock().unwrap();
        let index = cache.iter().position(|(k, _)| k == key)?;
        let (_, value) = cache.remove(index)?;
        crate::perf::occupancy(crate::perf::Cache::TlsSessions, cache.len());
        Some(value)
    }
    fn can_cache(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;
    use tokio_rustls::rustls::server::StoresServerSessions;
    #[test]
    fn bounded_session_ids_replace_and_consume() {
        let cache = Sessions::default();
        for i in 0..33 {
            assert!(cache.put(vec![i], vec![1]));
        }
        assert_eq!(cache.get(&[0]), None);
        assert!(cache.put(vec![2], vec![3]));
        assert_eq!(cache.take(&[2]), Some(vec![3]));
        assert_eq!(cache.take(&[2]), None);
        assert!(!cache.put(vec![0], vec![0; 16385]));
    }
}
