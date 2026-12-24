"""Generate SHA256SUMS, optional Ed25519 signature, and update.json for an rs-launcher release.

Modeled after abdm-rs's scripts/generate_update_manifest.py.
If UPDATE_SIGNING_KEY (PKCS#8 PEM Ed25519 private key) is present in the environment,
SHA256SUMS.sig and the `signed` field inside update.json are populated automatically.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import sys
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import quote

REPO = "ID-VerNe/rs-launcher"
SIGNING_CONTEXT = "rs-launcher release "


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def try_sign(message: bytes) -> str | None:
    pem = os.environ.get("UPDATE_SIGNING_KEY", "").strip()
    if not pem:
        return None
    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

    key = serialization.load_pem_private_key(pem.encode("utf-8"), password=None)
    if not isinstance(key, Ed25519PrivateKey):
        raise SystemExit("UPDATE_SIGNING_KEY must be an Ed25519 private key")
    sig = key.sign(message)
    key.public_key().verify(sig, message)
    return base64.b64encode(sig).decode("ascii")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--version", required=True)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--dist-dir", required=True)
    parser.add_argument("--notes-file", required=True)
    args = parser.parse_args()

    dist = Path(args.dist_dir)
    installer_name = f"rs-launcher-setup-{args.version}.exe"
    portable_name = f"rs-launcher-{args.version}-portable-x64.zip"
    installer = dist / installer_name
    portable = dist / portable_name
    for asset in (installer, portable):
        if not asset.is_file():
            raise SystemExit(f"missing release asset: {asset}")

    installer_sha = sha256_file(installer)
    portable_sha = sha256_file(portable)
    sums = f"{installer_sha}  {installer_name}\n{portable_sha}  {portable_name}\n"

    notes = Path(args.notes_file).read_text(encoding="utf-8").strip()
    base_url = f"https://github.com/{REPO}/releases/download/{quote(args.tag)}/"
    manifest: dict[str, object] = {
        "schema": 1,
        "version": args.version,
        "tag": args.tag,
        "published_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "html_url": f"https://github.com/{REPO}/releases/tag/{quote(args.tag)}",
        "notes": notes,
        "installer": {
            "name": installer_name,
            "size": installer.stat().st_size,
            "sha256": installer_sha,
            "url": base_url + quote(installer_name),
        },
    }

    sig_b64 = try_sign(f"{SIGNING_CONTEXT}{args.version}\n{sums}".encode("utf-8"))
    if sig_b64 is not None:
        manifest["signed"] = {"sums": sums, "sig": sig_b64}
        (dist / "SHA256SUMS.sig").write_text(sig_b64 + "\n", encoding="utf-8", newline="\n")

    (dist / "SHA256SUMS").write_text(sums, encoding="utf-8", newline="\n")
    (dist / "update.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(
        f"generated update.json for v{args.version}: "
        f"{installer_name} ({installer.stat().st_size} bytes, sha256 {installer_sha}, "
        f"signed={sig_b64 is not None})"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
