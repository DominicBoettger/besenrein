#!/usr/bin/env bash
# Owner workstation only. Upload one verified file without publishing the draft.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} != true ]] || { echo "Owner workstation required" >&2; exit 1; }
[[ $# == 4 ]] || { echo "Usage: publish-signed.sh OWNER/REPO TAG SIGNED_TAR TRUSTED_PUBLIC_KEY" >&2; exit 2; }
repo=$1 tag=$2 bundle=$3 public_key=$4
[[ $repo =~ ^[[:alnum:]_.-]+/[[:alnum:]_.-]+$ && $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$ ]] || exit 2
channel=stable
if [[ $tag == *-beta.* ]]; then channel=beta; fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
asset="j15-$channel.tar"
cp -- "$bundle" "$work/$asset"
"$(dirname "$0")/../install.sh" --verify-bundle "$work/$asset" "$public_key" "${tag#v}" "$channel"
[[ $(gh release view "$tag" --repo "$repo" --json isDraft --jq '.isDraft') == true ]] || { echo "Expected an existing draft" >&2; exit 1; }
gh release upload "$tag" "$work/$asset" --repo "$repo"
