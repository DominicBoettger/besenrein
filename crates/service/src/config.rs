use serde_json::{Value, json};
use std::sync::Arc;
use std::{
    env,
    fs::File,
    io::{self, Read},
    path::Path,
};

pub struct Settings {
    pub document: Value,
    pub id: String,
    pub prefix: String,
    pub friendly_name: String,
    pub host: String,
    pub port: u16,
    pub mqtt: bool,
    pub transport: rumqttc::Transport,
    pub credentials: Option<(String, String)>,
}

pub fn invalid(description: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, description)
}

impl Settings {
    pub fn load(demo: bool, path: &Path) -> io::Result<Self> {
        let document = if demo && !path.try_exists()? {
            let port = env::var("MQTT_TEST_PORT")
                .unwrap_or_else(|_| "1883".into())
                .parse::<u16>()
                .map_err(|_| invalid("Invalid demo broker port"))?;
            json!({"mqtt":{"enabled":true,"identity":{"identifier":"SyntheticDemoRobot"},"connection":{"host":env::var("MQTT_TEST_HOST").unwrap_or_else(|_|"mosquitto".into()),"port":port}}})
        } else {
            let mut bytes = Vec::new();
            File::open(path)?
                .take(256 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 256 * 1024 {
                return Err(invalid("Configuration exceeds size limit"));
            }
            serde_json::from_slice(&bytes).map_err(|_| invalid("Invalid configuration JSON"))?
        };
        let settings = Self::parse(document)?;
        settings.check_demo_broker(demo)?;
        Ok(settings)
    }

    pub(crate) fn check_demo_broker(&self, demo: bool) -> io::Result<()> {
        if demo
            && self.mqtt
            && !matches!(self.host.as_str(), "mosquitto" | "localhost")
            && !self
                .host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        {
            return Err(invalid("Demo MQTT must use the local broker"));
        }
        Ok(())
    }

    pub(crate) fn parse(document: Value) -> io::Result<Self> {
        if !document.is_object()
            || ["webserver", "mqtt", "networkAdvertisement"]
                .iter()
                .any(|key| document.get(key).is_some_and(|v| !v.is_object()))
        {
            return Err(invalid("Invalid settings object"));
        }
        let string = |key: &str, default: &str| {
            document
                .pointer(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(default)
                .to_owned()
        };
        let mut id = string("/mqtt/identity/identifier", "");
        if id.is_empty() {
            id = crate::identity::default_id();
        }
        let prefix = string("/mqtt/customizations/topicPrefix", "valetudo");
        if id.len() > 96
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            || prefix.len() > 128
            || prefix.contains(['#', '+', '\0'])
        {
            return Err(invalid("Invalid MQTT identity or prefix"));
        }
        if document
            .pointer("/mqtt/identity")
            .is_some_and(|v| !v.is_object() && !v.is_null())
            || document
                .pointer("/mqtt/identity/identifier")
                .is_some_and(|v| !v.is_string() && !v.is_null())
        {
            return Err(invalid("Invalid MQTT identity configuration"));
        }
        let connection = &document["mqtt"]["connection"];
        let mqtt = document["mqtt"]["enabled"].as_bool().unwrap_or(false);
        let transport = if connection["tls"]["enabled"] == true {
            let ca = match connection["tls"]["ca"].as_str().filter(|s| !s.is_empty()) {
                Some(s) => s.as_bytes().to_vec(),
                None => crate::read_limited(Path::new("/etc/ssl/cacert.pem"), 2_000_000)?,
            };
            let client = &connection["authentication"]["clientCertificate"];
            let auth = if client["enabled"] == true {
                Some((
                    client["certificate"]
                        .as_str()
                        .ok_or(invalid("Missing client certificate"))?
                        .as_bytes()
                        .to_vec(),
                    client["key"]
                        .as_str()
                        .ok_or(invalid("Missing client key"))?
                        .as_bytes()
                        .to_vec(),
                ))
            } else {
                None
            };
            use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
            let mut roots = rustls::RootCertStore::empty();
            for cert in CertificateDer::pem_slice_iter(&ca) {
                roots
                    .add(cert.map_err(|_| invalid("Invalid MQTT CA PEM"))?)
                    .map_err(|_| invalid("Invalid MQTT CA certificate"))?;
            }
            if roots.is_empty() {
                return Err(invalid("MQTT CA bundle is empty"));
            }
            let builder = rustls::ClientConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .with_root_certificates(roots);
            let cfg = if let Some((cert, key)) = auth {
                let chain = CertificateDer::pem_slice_iter(&cert)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| invalid("Invalid client chain"))?;
                let key = PrivateKeyDer::from_pem_slice(&key)
                    .map_err(|_| invalid("Invalid client key"))?;
                builder
                    .with_client_auth_cert(chain, key)
                    .map_err(|_| invalid("Client certificate and key mismatch"))?
            } else {
                builder.with_no_client_auth()
            };
            rumqttc::Transport::tls_with_config(cfg.into())
        } else if connection["authentication"]["clientCertificate"]["enabled"] == true {
            return Err(invalid("Client authentication requires MQTT TLS"));
        } else {
            rumqttc::Transport::Tcp
        };
        let auth = &connection["authentication"]["credentials"];
        let credentials = if auth["enabled"] == true {
            Some((
                auth["username"]
                    .as_str()
                    .ok_or(invalid("Missing MQTT username"))?
                    .into(),
                auth["password"]
                    .as_str()
                    .ok_or(invalid("Missing MQTT password"))?
                    .into(),
            ))
        } else {
            None
        };
        let port = u16::try_from(connection["port"].as_u64().unwrap_or(1883))
            .map_err(|_| invalid("Invalid broker port"))?;
        let host = string("/mqtt/connection/host", "");
        if mqtt && (host.is_empty() || port == 0) {
            return Err(invalid("Missing broker address"));
        }
        Ok(Self {
            friendly_name: string("/valetudo/customizations/friendlyName", &id),
            id,
            prefix,
            host,
            port,
            credentials,
            transport,
            mqtt,
            document,
        })
    }
    pub fn home_assistant(&self) -> bool {
        self.document
            .pointer("/mqtt/interfaces/homeassistant/enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }

    pub fn provide_map(&self) -> bool {
        self.document
            .pointer("/mqtt/customizations/provideMapData")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }

    pub fn base(&self) -> String {
        format!("{}/{}", self.prefix, self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_identity_and_rejects_invalid_topic_or_tls_downgrade() {
        let cfg = json!({"mqtt":{"enabled":true,"connection":{"host":"broker"},"identity":{"identifier":"Kitchen"},"customizations":{"topicPrefix":"robots/home"}}});
        let settings = Settings::parse(cfg.clone()).unwrap();
        assert_eq!(settings.base(), "robots/home/Kitchen");
        let mut bad = cfg.clone();
        bad["mqtt"]["identity"]["identifier"] = json!("a/+");
        assert!(Settings::parse(bad).is_err());
        let mut tls = cfg;
        tls["mqtt"]["connection"]["authentication"]["clientCertificate"]["enabled"] = json!(true);
        assert!(Settings::parse(tls).is_err());
    }
}
