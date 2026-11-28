"""Challenge guards inside the production tokio::select! macro in a disposable checkout."""
import os
from pathlib import Path
import subprocess

path = Path("crates/driver-j15/src/cloud.rs")
original = path.read_text()
case = "cloud::actor_contract::correlates_session_nonce_and_checked_status_before_publishing"
command = ["cargo", "test", "--locked", "-p", "besenrein-driver-j15", "--lib", case, "--", "--exact"]
mutants = {
    "accept replies from an obsolete session": ("Some(Event::Response(id,r)) if device.as_ref().is_some_and(|d|d.id==id)", "Some(Event::Response(_id,r)) if device.is_some()"),
    "accept a reply to another pending request": ("|p|Some(&p.nonce)==r.nonce.as_ref()", "|_|true"),
    "invalidate the primary after secondary disconnect": ("Some(Event::Lost(id)) if device.as_ref().is_some_and(|d|d.id==id)", "Some(Event::Lost(_id)) if device.is_some()"),
    "retain live state after primary disconnect": ("device=None;invalidate(&state,&map);last=None;", "device=None;last=None;"),
}
def check():
    return subprocess.run(command, capture_output=True, text=True, timeout=90, env=os.environ)

try:
    baseline = check()
    if baseline.returncode or "1 passed" not in baseline.stdout:
        raise RuntimeError("Actor baseline failed: " + baseline.stdout[-2000:] + baseline.stderr[-2000:])
    for name, (before, after) in mutants.items():
        if original.count(before) != 1:
            raise RuntimeError("Actor mutation requires review: " + name)
        path.write_text(original.replace(before, after))
        result = check()
        if result.returncode == 0 or "1 failed" not in result.stdout:
            raise RuntimeError("Actor mutation survived or failed to compile: " + name + "\n" + result.stderr[-1000:])
        print("caught", name, flush=True)
finally:
    path.write_text(original)
