#!/usr/bin/env python3
"""Inspect tracked release bytes. Findings never print matching data or private terms."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

def git(*args):
    return subprocess.check_output(["git", *args])

def public_path(name):
    top = name.split("/")[0]
    return (top not in {"analysis","reference","briefing",".devcontainer",".herdr","AGENTS.md","CLAUDE.md"}
            and not top.startswith("PROMPT")
            and not name.startswith("scripts/dev-")
            and name not in {"specs/CAPTURE-REQUESTS.md"})

PATTERNS = [
    ("private IPv4 address", rb"\b192\.168\.\d{1,3}\.\d{1,3}\b"),
    ("private key marker", rb"----+BEGIN (?:PGP PRIVATE KEY BLOCK|(?:[A-Z0-9]+ )*PRIVATE KEY)----+"),
    ("signing credential marker", rb"\b(?:[A-Z0-9]+_)*PRIVATE[_]KEY(?:_[A-Z0-9]+)*\b"),
    ("certificate material", rb"-----BEGIN CERTIFICATE-----\s+[A-Za-z0-9+/=]{40,}"),
    ("credential-bearing URL", rb"https?://[^/\s:@]+:[^/\s@]+@"),
    ("access token", rb"\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{35,}|AKIA[A-Z0-9]{16}|xox[baprs]-[0-9A-Za-z-]{20,}|sk-[A-Za-z0-9_-]{32,})\b"),
    ("private design link", rb"https?://claude\.ai/artifact/"),
]
PRIVATE_FILES = {".pem",".key",".crt",".cer",".der",".p12",".pfx",".so",".elf",".bin",".dump",".pcap",".pcapng",".zip",".gz",".tar",".sqlite",".log"}
REVIEW = "docs/reviewed-images.json"

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--history", action="store_true", help="require an isolated single-commit export")
    parser.add_argument("--builtin", action="store_true", help="allow running the public checks without an owner's private list")
    args=parser.parse_args()
    root=Path(git("rev-parse","--show-toplevel").decode().strip()).resolve()
    os.chdir(root)
    words=[]
    deny=os.environ.get("PRIVATE_DENYLIST")
    if deny:
        path=Path(deny).resolve()
        if path.is_relative_to(root) or not path.is_file():
            sys.exit("PRIVATE_DENYLIST must name a readable file outside the checkout")
        words=[s.strip().casefold() for s in path.read_text().splitlines() if s.strip() and not s.lstrip().startswith("#")]
        if not words:sys.exit("The private denylist has no entries")
    elif args.history or not args.builtin:
        sys.exit("Set PRIVATE_DENYLIST to an owner-controlled file outside this checkout")
    approved=json.loads(Path(REVIEW).read_text())
    errors=[]
    def inspect(name,data,location):
        label=location if not any(w in name.casefold() for w in words) else "(private path)"
        folded=(name+"\n"+data.decode("utf-8",errors="replace")).casefold()
        if any(w in folded for w in words):errors.append((label,"private denylist"))
        if not public_path(name) and args.history:errors.append((label,"excluded development path"))
        # The owner's public release verification key is the only allowed PEM: exactly one
        # Ed25519 public key block (60 base64 characters), nothing else in the file.
        trust_anchor = name == "release-public.pem" and re.fullmatch(
            rb"-----BEGIN PUBLIC KEY-----\n[A-Za-z0-9+/]{59}=\n-----END PUBLIC KEY-----\n", data) is not None
        if (Path(name).suffix.lower() in PRIVATE_FILES or re.search(r"\.so\.\d",name)) and not trust_anchor:
            errors.append((label,"restricted file type"))
        if public_path(name) and re.search(rb"/(?:home|Users)/[A-Za-z0-9_.-]+/", data):
            errors.append((label,"personal home directory"))
        try:
            data.decode("utf-8")
            binary = b"\0" in data
        except UnicodeDecodeError:
            binary = True
        if binary:
            if name not in approved or hashlib.sha256(data).hexdigest()!=approved[name]:
                errors.append((label,"unreviewed binary asset"))
        emails = re.findall(rb"[A-Za-z0-9_.+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}",data)
        if name=="scripts/export-public.sh" or location=="commit metadata":
            emails=[email for email in emails if email!=b"release@" + b"example.invalid"
                    and not (location=="commit metadata" and re.fullmatch(rb"[0-9]+\+DominicBoettger@users\.noreply\.github\.com",email))]
        upstream_notice = (name == "ui/licenses/react-remove-scroll-bar.txt"
                           and hashlib.sha256(data).hexdigest() == "a79aae0c0f21990d9d963bb3c5a79cdcea9a46f8523ba55c58d7fe776b6ebc84")
        if emails and not upstream_notice:
            errors.append((label,"email address outside third-party attribution"))
        # Local signing instructions and the two disposable-key interoperability
        # tests are intentional. Hosted workflows must not invoke local signing.
        owner_tool = b"sign-" + b"release.sh"
        local_files = {"scripts/" + owner_tool.decode(), "crates/supervisor/tests/release.sh",
                       "crates/supervisor/tests/upgrade.sh"}
        if owner_tool in data and not name.endswith(".md") and name not in local_files:
            errors.append((label, "owner signing tool reference outside local procedure"))
        if name.startswith(".github/workflows/"):
            public_inputs = data
            if name == ".github/workflows/release.yml":
                for variable in (b"RELEASE_SEQUENCE", b"J15_RELEASE_PUBLIC_KEY_HEX"):
                    public_inputs = public_inputs.replace(b"${{ vars." + variable + b" }}", b"")
            if re.search(rb"(?i)\bvars\b", public_inputs):
                errors.append((label, "unapproved repository variable"))
            if re.search(rb"(?i)\bsecrets\b|pull_request_target|pkeyutl[^\n]*\s-sign\b|\bjust\s+ci\b|scripts/ci\.sh|tests/(?:upgrade|release)\.sh", data):
                errors.append((label, "forbidden hosted signing or credential access"))
            for line in data.splitlines():
                if re.search(rb"gh\s+release\s+create\b", line) and b"--draft " not in line:
                    errors.append((label, "release creation must be draft-only"))
                if re.search(rb"gh\s+release\s+upload\b|--draft(?:=|\s+)false\b|publish-signed\.sh", line):
                    errors.append((label, "owner-only release operation"))
        for reason,pattern in PATTERNS:
            if re.search(pattern,data):errors.append((label,reason))
    entries=git("ls-files","--stage","-z").split(b"\0")
    for entry in filter(None,entries):
        meta,raw=entry.split(b"\t",1)
        name=os.fsdecode(raw); path=Path(name)
        if meta.split()[0] not in (b"100644",b"100755") or path.is_symlink() or not path.is_file():
            errors.append(("tracked entry","nonregular file"));continue
        inspect(name,path.read_bytes(),name)
    if args.history:
        commits=git("rev-list","--all").splitlines()
        if (len(commits) != 1 or git("remote").strip() or git("status", "--porcelain").strip()
                or git("ls-files", "--others", "--directory", "-z")):
            sys.exit("Expected one clean local commit with no remotes")
        # Inspect all stored objects, including objects outside the visible branch.
        reachable=set(x.split(b" ",1)[0] for x in git("rev-list","--objects","--all").splitlines())
        objects=set(git("cat-file","--batch-all-objects","--batch-check=%(objectname)").splitlines())
        if objects!=reachable:sys.exit("Export contains unreachable Git objects")
        inspect("commit",git("cat-file","commit",commits[0].decode()),"commit metadata")
        for entry in filter(None,git("ls-tree","-rz","HEAD").split(b"\0")):
            meta,raw=entry.split(b"\t",1)
            name=os.fsdecode(raw)
            inspect(name,git("cat-file","blob",meta.split()[2].decode()),name)
    if errors:
        for label,reason in sorted(set(errors)):print(f"{reason}: {label}",file=sys.stderr)
        return 1
    print(f"Audited {len(entries)-1} tracked files; reviewed binaries, secret patterns and {'private terms' if words else 'public checks only'} passed.")
    return 0
if __name__=="__main__":sys.exit(main())
