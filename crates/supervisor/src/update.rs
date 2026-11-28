use crate::storage::{State, json, limited, lock, persist, recovery_health, release};
use crate::{Result, fail};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, SystemTime};

const MAX_BINARY: u64 = 8_000_000;
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub sequence: u64,
    pub version: String,
    pub channel: String,
    pub service_sha256: String,
    #[serde(default)]
    pub supervisor_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supervisor_protocol: Option<u32>,
    pub installer_sha256: String,
    pub ui_sha256: String,
}

fn member<R: Read>(entry: &tar::Entry<'_, R>, name: &str, cap: u64) -> Result<()> {
    if entry.path_bytes().as_ref() != name.as_bytes()
        || !entry.header().entry_type().is_file()
        || entry.size() > cap
    {
        return fail("unexpected release member, type or size");
    }
    Ok(())
}

/// The archive is streamed in a fixed order. Only verified service files are activated.
pub(super) fn unpack(
    input: impl Read,
    staging: &Path,
    key: &[u8],
    channel: &str,
    eligible: impl FnOnce(&Manifest) -> Result<()>,
) -> Result<Manifest> {
    let mut archive = tar::Archive::new(input.take(28_000_000));
    let mut entries = archive.entries()?.raw(true);
    let mut next = || -> Result<_> {
        entries
            .next()
            .ok_or("missing release member")?
            .map_err(Into::into)
    };
    let entry = next()?;
    member(&entry, "manifest.json", 4096)?;
    let document = limited(entry, 4096)?;
    let sig = next()?;
    member(&sig, "manifest.sig", 64)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&document, &limited(sig, 64)?)
        .map_err(|_| "manifest signature rejected")?;
    let manifest: Manifest = serde_json::from_slice(&document)?;
    if !matches!(channel, "stable" | "beta")
        || manifest.channel != channel
        || manifest.sequence == 0
        || manifest.version.is_empty()
        || manifest.version.len() > 64
    {
        return fail("invalid release or channel");
    }
    eligible(&manifest)?;
    for (name, expected, maximum) in [
        ("service", &manifest.service_sha256, MAX_BINARY),
        ("supervisor", &manifest.supervisor_sha256, MAX_BINARY),
        ("install.sh", &manifest.installer_sha256, 128_000),
        ("ui.tar", &manifest.ui_sha256, 10_000_000),
    ] {
        if name == "supervisor" && expected.is_empty() {
            if manifest.supervisor_protocol.is_some() {
                return fail("supervisor protocol without binary");
            }
            continue;
        }
        let mut entry = next()?;
        member(&entry, name, maximum)?;
        let mut hash = Sha256::new();
        let destination = staging.join(name);
        let mut output = File::create_new(&destination)?;
        let mut buffer = [0; 8192];
        let mut total = 0;
        loop {
            let count = entry.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            total += count as u64;
            hash.update(&buffer[..count]);
            output.write_all(&buffer[..count])?;
        }
        if total != entry.size() || hex::encode(hash.finalize()) != *expected {
            return fail("release checksum mismatch");
        }
        output.set_permissions(fs::Permissions::from_mode(0o700))?;
        output.sync_all()?;
    }
    if entries.next().is_some() {
        return fail("unexpected trailing member");
    }
    unpack_ui(staging)?;
    crate::storage::write_json(&staging.join("manifest.json"), &manifest)?;
    Ok(manifest)
}

pub fn key() -> Result<Vec<u8>> {
    validate_key(option_env!("J15_RELEASE_PUBLIC_KEY_HEX"))
}

pub(super) fn validate_key(key: Option<&str>) -> Result<Vec<u8>> {
    let key = key.ok_or("this unsigned development build has no release verification key")?;
    let key = hex::decode(key)?;
    if key.len() != 32 {
        return fail("invalid embedded release verification key");
    }
    Ok(key)
}

pub(super) fn stream(source: &str) -> Result<Box<dyn Read>> {
    let ca = std::env::var_os("J15_CA_BUNDLE").unwrap_or_else(|| "/etc/ssl/cacert.pem".into());
    stream_with_ca(source, Path::new(&ca))
}

pub(super) fn stream_with_ca(source: &str, ca: &Path) -> Result<Box<dyn Read>> {
    if source.starts_with("https://") {
        let pem = limited(File::open(ca)?, 1_000_000)?;
        let mut certs = Vec::new();
        for item in ureq::tls::parse_pem(&pem) {
            if let ureq::tls::PemItem::Certificate(cert) = item? {
                certs.push(cert);
            }
        }
        if certs.is_empty() {
            return fail("empty CA bundle");
        }
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(certs.into())
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            .timeout_global(Some(Duration::from_secs(90)))
            .build()
            .into();
        let response = agent
            .get(source)
            .call()
            .map_err(|_| "HTTPS update request failed")?;
        Ok(Box::new(response.into_body().into_reader()))
    } else if source.contains("://") {
        fail("update URL requires HTTPS")
    } else {
        Ok(Box::new(File::open(source)?))
    }
}

pub(crate) fn validate_boot_hook(root: &Path) -> Result<()> {
    let hook = root.join(besenrein_firmware::platform::POSTBOOT);
    if !std::process::Command::new("sh")
        .arg("-n")
        .arg(hook)
        .status()?
        .success()
    {
        return fail("boot hook failed target shell syntax check");
    }
    Ok(())
}

pub fn install(root: &Path, health_path: &Path, source: &str, channel: &str) -> Result<()> {
    validate_boot_hook(root)?;
    crate::handoff::verify_running(root, health_path)?;
    install_signed(root, health_path, source, channel, &key()?)
}

pub(super) fn install_signed(
    root: &Path,
    health_path: &Path,
    source: &str,
    channel: &str,
    key: &[u8],
) -> Result<()> {
    let _guard = lock(root, "update.lock")?;
    let state: State = json(&root.join("state.json"))?;

    if state.pending {
        return fail("a release is already in probation");
    }
    let releases = root.join("releases");
    let stage = tempfile::tempdir_in(&releases)?;
    let manifest = unpack(stream(source)?, stage.path(), key, channel, |manifest| {
        let available = manifest.sequence > state.high_water;
        let path = health_path.with_file_name("j15-update.json");
        let body = serde_json::json!({"installed":state.current,"available":available,"version":manifest.version,"sequence":manifest.sequence,"channel":manifest.channel});
        if json::<serde_json::Value>(&path).ok().as_ref() != Some(&body) {
            crate::storage::write_json(&path, &body)?;
        }
        state.stage(manifest.sequence)?;
        crate::storage::Running::confirm(health_path, state.current)?;
        if !recovery_health(root, health_path, SystemTime::now())?.eligible() {
            return fail(
                "update requires docked idle outside DND and confirmed quiet-volume safety",
            );
        }
        Ok(())
    })?;
    let candidate = state.stage(manifest.sequence)?;
    crate::storage::Running::confirm(health_path, state.current)?;
    if !recovery_health(root, health_path, SystemTime::now())?.eligible() {
        return fail("health changed during download");
    }
    crate::handoff::prepare(root, &state, stage.path(), &manifest)?;
    commit_release(root, stage.path(), &candidate)?;
    let current = serde_json::json!({"installed":candidate.current,"available":false,"version":manifest.version,"sequence":manifest.sequence,"channel":manifest.channel});
    crate::storage::write_json(&health_path.with_file_name("j15-update.json"), &current)?;
    Ok(())
}

pub(super) fn commit_release(root: &Path, stage: &Path, candidate: &State) -> Result<()> {
    let dest = release(root, candidate.current);
    // Only an interrupted pre-commit activation can leave this higher sequence behind.
    if dest.exists() {
        fs::remove_dir_all(&dest)?;
    }
    fs::rename(stage, dest)?;
    File::open(root.join("releases"))?.sync_all()?;
    crate::handoff::checkpoint("release-renamed");
    persist(root, candidate)
}

pub fn unpack_ui(staging: &Path) -> Result<()> {
    use std::path::Component;
    let ui = staging.join("ui");
    fs::create_dir(&ui)?;
    let input = File::open(staging.join("ui.tar"))?;
    let mut archive = tar::Archive::new(input);
    for (index, entry) in archive.entries()?.raw(true).enumerate() {
        let mut entry = entry?;
        let path = entry.path()?;
        if index >= 2048
            || !entry.header().entry_type().is_file()
            || entry.size() > 10_000_000
            || path.as_os_str().len() > 256
            || !path.components().all(|c| matches!(c, Component::Normal(_)))
        {
            return fail("invalid UI asset");
        }
        let path = ui.join(path);
        fs::create_dir_all(path.parent().ok_or("missing asset directory")?)?;
        let mut out = File::create_new(&path)?;
        let len = std::io::copy(&mut entry, &mut out)?;
        if len != entry.size() {
            return fail("truncated UI asset");
        }
        out.sync_all()?;
        for dir in path.ancestors().skip(1).take_while(|p| p.starts_with(&ui)) {
            File::open(dir)?.sync_all()?;
        }
    }
    if !ui.join("index.html").is_file() {
        return fail("missing UI entry point");
    }
    fs::remove_file(staging.join("ui.tar"))?;
    Ok(())
}
