#!/usr/bin/env python3
"""A stand-in for the authenticating proxy, FOR TRYING PLACE ON ONE MACHINE ONLY.

place has no login: it learns who you are from headers a proxy adds, and trusts them only when the TCP peer is a trusted proxy
(by default 127.0.0.1). This script is such a proxy without the authentication: it adds the identity you give on its command
line to every request, whoever sends it. It listens on 127.0.0.1 only. Anyone on this machine who can reach its port is the
person it names; never run it where that matters, and never bind it to another address.

Like a real proxy it first REMOVES the identity headers (and Forwarded-* headers) a client sent, then adds its own.

    python3 tryout-proxy.py --user alice --groups users --name "Alice A" --port 8481
    python3 tryout-proxy.py --user boss --groups site-admins --port 8482

Then open http://127.0.0.1:8481/ and http://127.0.0.1:8482/ in two windows, as two people.
"""
import argparse
import http.client
import http.server
import socketserver
import sys

IDENTITY = ("remote-user", "remote-groups", "remote-name", "remote-email")
STRIPPED = IDENTITY + ("x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "forwarded", "x-real-ip", "authorization")
HOP_BY_HOP = ("connection", "keep-alive", "proxy-authenticate", "proxy-authorization", "te", "trailers", "transfer-encoding", "upgrade")


def upstream_headers(client_headers, user, groups, name, email):
    """The headers sent on to place: the client's, minus anything that claims an identity, plus the one this proxy asserts."""
    out = [(k, v) for k, v in client_headers if k.lower() not in STRIPPED and k.lower() not in HOP_BY_HOP and k.lower() != "host"]
    out.append(("Remote-User", user))
    out.append(("Remote-Groups", groups))
    if name:
        out.append(("Remote-Name", name))
    if email:
        out.append(("Remote-Email", email))
    return out


def make_handler(upstream_host, upstream_port, user, groups, name, email):
    class Handler(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.0"  # the answer ends when the connection closes: that also carries a Server-Sent Events stream

        def _forward(self):
            length = int(self.headers.get("Content-Length") or 0)
            body = self.rfile.read(length) if length else None
            conn = http.client.HTTPConnection(upstream_host, upstream_port, timeout=3600)
            try:
                headers = dict(upstream_headers(self.headers.items(), user, groups, name, email))
                conn.request(self.command, self.path, body=body, headers=headers)
                resp = conn.getresponse()
                self.send_response(resp.status)
                for k, v in resp.getheaders():
                    if k.lower() not in HOP_BY_HOP and k.lower() != "content-length":
                        self.send_header(k, v)
                self.send_header("Connection", "close")
                self.end_headers()
                while True:
                    chunk = resp.read1(8192) if hasattr(resp, "read1") else resp.read(8192)
                    if not chunk:
                        break
                    self.wfile.write(chunk)
                    self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                pass
            except OSError as e:
                self.send_error(502, "place is not reachable: %s" % e.__class__.__name__)
            finally:
                conn.close()

        do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = _forward

        def log_message(self, fmt, *args):
            sys.stderr.write("%s %s\n" % (user, fmt % args))

    return Handler


class Server(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--user", required=True, help="the login to assert")
    p.add_argument("--groups", default="", help="comma-separated groups to assert")
    p.add_argument("--name", default="", help="display name")
    p.add_argument("--email", default="")
    p.add_argument("--port", type=int, required=True, help="where to listen (on 127.0.0.1)")
    p.add_argument("--upstream", default="127.0.0.1:8470", help="where place listens")
    a = p.parse_args()
    host, _, port = a.upstream.rpartition(":")
    srv = Server(("127.0.0.1", a.port), make_handler(host, int(port), a.user, a.groups, a.name, a.email))
    print("asserting %r in %r on http://127.0.0.1:%d/ -> %s" % (a.user, a.groups, a.port, a.upstream), file=sys.stderr)
    srv.serve_forever()


if __name__ == "__main__":
    main()
