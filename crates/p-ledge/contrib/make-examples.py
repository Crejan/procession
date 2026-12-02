#!/usr/bin/env python3
"""Makes the onboarding examples of this directory anew, with new throwaway keys.

Run: python3 -I crates/p-ledge/contrib/make-examples.py
Needs ssh-keygen and openssl. Private keys live in a 0700 directory under
$TMPDIR that is removed at the end. Kept from the files already here: the
approvals CA and the VPN's CA (public parts of eva-lab.pledge); the TLS root
is testdata/tls_root.pem. The SSH CA and every key of a person or a service
are new each time.
"""
import base64, hashlib, hmac, json, os, shutil, subprocess, tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
CODE = "TEST-CODE-ONLY-2345"
EXPIRES = "2099-01-01T00:00:00Z"
RELEASE = {"tag": "release-2026-12-01", "sha256": "sha256:e0b9f2649e260a6176ae8339caf03183af514158484d194b5c7d4aa9565c345d"}
BROKER = {"address": "page.example:8443", "server_name": "page.example"}
KEY = bytes(base64.b32decode(CODE.replace("-", "")))
b64 = lambda b: base64.b64encode(b).decode()
compact = lambda d: json.dumps(d, separators=(",", ":")).encode()


def run(*cmd, **kw):
    return subprocess.run(cmd, check=True, capture_output=True, **kw).stdout


def keygen(tmp, name, kind="ed25519"):
    for f in tmp.glob(name + "*"):
        f.unlink()
    run("ssh-keygen", "-q", "-t", kind, "-N", "", "-C", "", "-f", str(tmp / name), *(["-b", "256"] if kind == "ecdsa" else []))
    return (tmp / name).read_text() and " ".join((tmp / (name + ".pub")).read_text().split()[:2])


def tag(label, doc):
    return hmac.new(KEY, label.encode() + b"\0" + doc, hashlib.sha256).digest()


def sign(tmp, key, namespace, doc):
    return run("ssh-keygen", "-Y", "sign", "-f", str(tmp / key), "-n", namespace, input=doc)


def bundle(tmp, person, site, invite, ssh_ca, vpn):
    doc = {"v": 1, "type": "pledge-setup", "site": site, "person": person, "invite": invite, "expires": EXPIRES,
           "broker": BROKER, "tls_root": (HERE.parent / "testdata/tls_root.pem").read_text(), "approvals_ca": ANCHORS["approvals_ca"],
           "ssh_ca": ssh_ca, "release": RELEASE}
    if vpn:
        doc["vpn"] = {"server": f"vpn.{site}.example", "remote_id": f"gate.{site}.example", "client_ca": ANCHORS["vpn_ca"]}
    doc = compact(doc)
    (HERE / f"{person}-{site}.pledge").write_text(json.dumps({"doc": b64(doc), "mac": b64(tag("pledge-setup-v1@procession", doc))}, separators=(",", ":")) + "\n")
    return doc


def enrolment(tmp, person, site, invite, bundle_doc, at, vpn):
    keys = {"confirmed": keygen(tmp, "confirmed", "ecdsa"), "automatic": keygen(tmp, "automatic"),
            "delegation": keygen(tmp, "delegation"), "connection": keygen(tmp, "connection")}
    doc = {"v": 1, "type": "enrolment", "site": site, "person": person, "invite": invite,
           "bundle": "sha256:" + hashlib.sha256(bundle_doc).hexdigest(), "at": at, "keys": keys}
    if vpn:
        run("openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256", "-out", str(tmp / "vpn.pem"))
        doc["vpn_request"] = b64(run("openssl", "req", "-new", "-key", str(tmp / "vpn.pem"), "-subj", f"/CN={person}", "-outform", "DER"))
    doc = compact(doc)
    env = {"doc": b64(doc), "doc_sig": b64(sign(tmp, "connection", "enrolment-v1@procession", doc)), "mac": b64(tag("enrolment-v1@procession", doc))}
    (HERE / f"{person}-{site}.enrolment").write_text(json.dumps(env, separators=(",", ":")) + "\n")


def service(tmp, ca, host, name, url, at):
    for key in ("host", "service"):
        keygen(tmp, key)
    validity = ["-V", "20260101000000Z:20991231000000Z", "-z", "0"]
    run("ssh-keygen", "-q", "-s", str(tmp / ca), "-I", name, "-h", "-n", f"{host},{url.split('/')[2].split(':')[0]}", *validity, str(tmp / "host.pub"))
    run("ssh-keygen", "-q", "-s", str(tmp / "host"), "-I", f"{name}@{host}", "-n", f"{name}@{host}", *validity, str(tmp / "service.pub"))
    doc = compact({"v": 1, "type": "service", "host": host, "name": name, "url": url, "at": at})
    sig = run("ssh-keygen", "-Y", "sign", "-f", str(tmp / "service-cert.pub"), "-n", "service-v1@procession", input=doc)
    host_cert = " ".join((tmp / "host-cert.pub").read_text().split()[:2])
    env = {"doc": b64(doc), "doc_sig": b64(sig), "host_cert": host_cert}
    (HERE / "service-entry.json").write_text(json.dumps(env, separators=(",", ":")) + "\n")


old = json.loads(base64.b64decode(json.loads((HERE / "eva-lab.pledge").read_text())["doc"]))
ANCHORS = {"approvals_ca": old["approvals_ca"], "vpn_ca": old["vpn"]["client_ca"]}
tmp = Path(tempfile.mkdtemp(dir=os.environ.get("TMPDIR")))
try:
    os.chmod(tmp, 0o700)
    ssh_ca = keygen(tmp, "ssh_ca")
    for person, site, invite, at, vpn in [("kim", "harbor", "6d0f6f0a-3c1b-4a6e-9f57-2b8f4f0f9c31", "2026-11-30T12:00:00Z", False),
                                          ("eva", "lab", "2bd37a85-ba29-4f1b-9034-46c9e9221155", "2026-11-30T11:00:00Z", True)]:
        doc = bundle(tmp, person, site, invite, ssh_ca, vpn)
        enrolment(tmp, person, site, invite, doc, at, vpn)
    service(tmp, "ssh_ca", "player.example", "player", "https://player.harbor.example:8444/mcp", "2026-11-30T12:00:00Z")
    config = HERE / "config.json"
    cfg = json.loads(config.read_text())
    cfg["broker"]["ssh_ca"] = ssh_ca
    cfg["person"], cfg["broker"]["site"] = "kim", "harbor"
    config.write_text(json.dumps(cfg, indent=2) + "\n")
finally:
    shutil.rmtree(tmp)
