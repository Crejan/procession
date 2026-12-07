#!/usr/bin/env python3
"""Makes the onboarding examples of this directory anew, with new throwaway keys.

Run: python3 -I crates/p-ledge/contrib/make-examples.py        all of them
     python3 -I crates/p-ledge/contrib/make-examples.py vpn    those of eva and lab only
     python3 -I crates/p-ledge/contrib/make-examples.py backup noa-lab.pledge and noa-lab.enrolment only
Needs ssh-keygen and openssl 3.4 or later. Private keys live in a 0700
directory under $TMPDIR that is removed at the end. Kept from the files already
here: the approvals CA (the public part in eva-lab.pledge) and, with `vpn`, the
SSH CA; the TLS root is testdata/tls_root.pem. Every other key is new each
time, the VPN's CA among them: its private half signs the VPN certificates.
noa-lab.pledge takes the anchors and the `vpn` of the eva-lab.pledge that is
there; the provider's host key in it is new, and only its public half is kept.
noa-lab.enrolment answers it, with a VPN request and a P-256 `backup_key`.
"""
import base64, hashlib, hmac, json, os, shutil, subprocess, sys, tempfile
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


def seal(name, doc):
    (HERE / name).write_text(json.dumps({"doc": b64(doc), "mac": b64(tag("pledge-setup-v1@procession", doc))}, separators=(",", ":")) + "\n")


def with_backup(tmp):
    """The bundle of noa at lab (eva's anchors and VPN, and a backup target) and the request that answers it."""
    doc = json.loads(base64.b64decode(json.loads((HERE / "eva-lab.pledge").read_text())["doc"]))
    doc.update(person="noa", invite="9a3e1c58-7d24-4b0e-8c6a-51f2d9b7e043")
    doc["backup"] = {"host": "backup.lab.example", "port": 22, "user": "mac-noa", "path": "restic/noa",
                     "host_key": keygen(tmp, "provider"), "fresh_within_hours": 72, "stale_after_hours": 336}
    sealed = compact(doc)
    seal("noa-lab.pledge", sealed)
    enrolment(tmp, "noa", "lab", doc["invite"], sealed, "2026-12-07T12:00:00Z", True, backup=True)


def bundle(tmp, person, site, invite, ssh_ca, vpn):
    doc = {"v": 1, "type": "pledge-setup", "site": site, "person": person, "invite": invite, "expires": EXPIRES,
           "broker": BROKER, "tls_root": (HERE.parent / "testdata/tls_root.pem").read_text(), "approvals_ca": ANCHORS["approvals_ca"],
           "ssh_ca": ssh_ca, "release": RELEASE}
    if vpn:
        doc["vpn"] = {"server": f"vpn.{site}.example", "remote_id": f"gate.{site}.example", "client_ca": vpn,
                      "domain": f"vpn.{site}.example", "signer": f"https://signer.{site}.example:9000"}
    doc = compact(doc)
    seal(f"{person}-{site}.pledge", doc)
    return doc


def enrolment(tmp, person, site, invite, bundle_doc, at, vpn, backup=False):
    keys = {"confirmed": keygen(tmp, "confirmed", "ecdsa"), "automatic": keygen(tmp, "automatic"),
            "delegation": keygen(tmp, "delegation"), "connection": keygen(tmp, "connection")}
    doc = {"v": 1, "type": "enrolment", "site": site, "person": person, "invite": invite,
           "bundle": "sha256:" + hashlib.sha256(bundle_doc).hexdigest(), "at": at, "keys": keys}
    if vpn:
        doc["vpn_request"] = b64(request(tmp, "vpn" if not backup else "vpn-noa", person))
    if backup:
        doc["backup_key"] = keygen(tmp, "backup", "ecdsa")
    doc = compact(doc)
    env = {"doc": b64(doc), "doc_sig": b64(sign(tmp, "connection", "enrolment-v1@procession", doc)), "mac": b64(tag("enrolment-v1@procession", doc))}
    (HERE / f"{person}-{site}.enrolment").write_text(json.dumps(env, separators=(",", ":")) + "\n")


def request(tmp, name, person):
    """A new P-256 key `name` and its signing request, in PEM beside it and returned in DER."""
    run("openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256", "-out", str(tmp / f"{name}.key"))
    run("openssl", "req", "-new", "-key", str(tmp / f"{name}.key"), "-subj", f"/CN={person}", "-out", str(tmp / f"{name}.csr"))
    return run("openssl", "req", "-in", str(tmp / f"{name}.csr"), "-outform", "DER")


CA = ["basicConstraints=critical,CA:TRUE,pathlen:1", "keyUsage=critical,keyCertSign,cRLSign"]
SIGNER = ["basicConstraints=critical,CA:TRUE,pathlen:0", CA[1]]
LEAF = ["keyUsage=critical,digitalSignature", "extendedKeyUsage=serverAuth,clientAuth"]


def certify(tmp, name, issuer, extensions, start, end):
    """Signs `name`.csr by `issuer` (itself where they are one) and returns the certificate in PEM."""
    (tmp / "ext").write_text("\n".join(extensions) + "\n")
    by = ["-signkey", str(tmp / f"{name}.key")] if issuer == name else ["-CA", str(tmp / f"{issuer}.crt"), "-CAkey", str(tmp / f"{issuer}.key")]
    run("openssl", "x509", "-req", "-in", str(tmp / f"{name}.csr"), *by, "-sha256", "-extfile", str(tmp / "ext"),
        "-not_before", start, "-not_after", end, "-out", str(tmp / f"{name}.crt"))
    return (tmp / f"{name}.crt").read_text()


def authority(tmp, name, issuer, title, extensions=CA):
    request(tmp, name, title)
    return certify(tmp, name, issuer or name, extensions, "20261101000000Z", "20311101000000Z")


def vpn_documents(tmp, intermediate, root):
    """The VPN certificates of eva at lab: one that is good beside eva-lab.enrolment, and those refused."""
    domain = "vpn.lab.example"
    mail = "email:eva@lab.example"
    good = [f"email:eva@admins.{domain}", f"email:eva@users.{domain}"]
    not_a_ca = authority(tmp, "not-a-ca", "root", "lab VPN no CA", ["basicConstraints=critical,CA:FALSE"])
    authority(tmp, "other-root", None, "another VPN CA")
    foreign = authority(tmp, "foreign", "other-root", "another VPN signer")
    request(tmp, "other", "eva")

    def leaf(names, key="vpn", issuer="intermediate", extensions=LEAF, start="20261201000000Z"):
        if key != "leaf":
            shutil.copy(tmp / f"{key}.csr", tmp / "leaf.csr")
        san = ["subjectAltName=" + ",".join([mail, *names, "DNS:eva.lab.example"])]
        return certify(tmp, "leaf", issuer, [*extensions, *san], start, "20270130000000Z")

    def write(path, chain, person="eva"):
        doc = {"v": 1, "type": "vpn-certificate", "site": "lab", "person": person, "chain": chain}
        (HERE / path).write_bytes(compact(doc) + b"\n")

    write("eva-lab.vpn", [leaf(good), intermediate])
    shutil.rmtree(HERE / "vpn-refused", ignore_errors=True)
    (HERE / "vpn-refused").mkdir()
    refused = lambda name, chain, **kw: write(f"vpn-refused/{name}.vpn", chain, **kw)
    refused("other-person", [leaf(good), intermediate], person="kim")
    refused("other-key", [leaf(good, key="other"), intermediate])
    refused("another-login", [leaf([*good, f"email:kim@admins.{domain}"]), intermediate])
    refused("two-labels", [leaf([*good, f"email:eva@db.admins.{domain}"]), intermediate])
    refused("upper-case", [leaf([f"email:eva@Admins.{domain}"]), intermediate])
    refused("the-domain-itself", [leaf([*good, f"email:eva@{domain}"]), intermediate])
    refused("identity-twice", [leaf([*good, good[0]]), intermediate])
    refused("no-identity", [leaf([]), intermediate])
    refused("older", [leaf(good, start="20261130000000Z"), intermediate])
    refused("signed-by-the-root", [leaf(good, issuer="root"), root])
    refused("root-in-the-chain", [leaf(good), intermediate, root])
    refused("without-intermediate", [leaf(good)])
    refused("intermediate-no-ca", [leaf(good, issuer="not-a-ca"), not_a_ca])
    refused("intermediate-of-another-root", [leaf(good, issuer="foreign"), foreign])
    refused("signed-by-another", [leaf(good, issuer="foreign"), intermediate])
    refused("persons-certificate-a-ca", [leaf(good, extensions=CA), intermediate])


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


only_vpn = sys.argv[1:] == ["vpn"]
only_backup = sys.argv[1:] == ["backup"]
if sys.argv[1:] and not (only_vpn or only_backup):
    sys.exit("usage: make-examples.py [vpn | backup]")
old = json.loads(base64.b64decode(json.loads((HERE / "eva-lab.pledge").read_text())["doc"]))
ANCHORS = {"approvals_ca": old["approvals_ca"]}
tmp = Path(tempfile.mkdtemp(dir=os.environ.get("TMPDIR")))
try:
    os.chmod(tmp, 0o700)
    if only_backup:
        with_backup(tmp)
        sys.exit()
    ssh_ca = old["ssh_ca"] if only_vpn else keygen(tmp, "ssh_ca")
    root = authority(tmp, "root", None, "lab VPN CA")
    intermediate = authority(tmp, "intermediate", "root", "lab VPN signer", SIGNER)
    for person, site, invite, at, vpn in [("kim", "harbor", "6d0f6f0a-3c1b-4a6e-9f57-2b8f4f0f9c31", "2026-11-30T12:00:00Z", None),
                                          ("eva", "lab", "2bd37a85-ba29-4f1b-9034-46c9e9221155", "2026-11-30T11:00:00Z", root)]:
        if only_vpn and not vpn:
            continue
        doc = bundle(tmp, person, site, invite, ssh_ca, vpn)
        enrolment(tmp, person, site, invite, doc, at, vpn)
    vpn_documents(tmp, intermediate, root)
    with_backup(tmp)
    if not only_vpn:
        service(tmp, "ssh_ca", "player.example", "player", "https://player.harbor.example:8444/mcp", "2026-11-30T12:00:00Z")
        config = HERE / "config.json"
        cfg = json.loads(config.read_text())
        cfg["broker"]["ssh_ca"] = ssh_ca
        cfg["person"], cfg["broker"]["site"] = "kim", "harbor"
        config.write_text(json.dumps(cfg, indent=2) + "\n")
finally:
    shutil.rmtree(tmp)
