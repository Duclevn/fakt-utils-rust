import http.server, sys, os
D = sys.argv[1]
class H(http.server.BaseHTTPRequestHandler):
    def respond(self):
        p = self.path
        name = 'ca.crl' if p.startswith('/ca.crl') else 'ocsp-good.der' if p.startswith('/ocsp-good') else 'ocsp-revoked.der' if p.startswith('/ocsp-revoked') else None
        if self.command == 'POST':
            n = int(self.headers.get('Content-Length', 0)); self.rfile.read(n)
        if not name:
            self.send_response(404); self.end_headers(); return
        data = open(os.path.join(D, name), 'rb').read()
        self.send_response(200)
        self.send_header('Content-Type', 'application/pkix-crl' if name.endswith('crl') else 'application/ocsp-response')
        self.send_header('Content-Length', str(len(data))); self.end_headers(); self.wfile.write(data)
        sys.stderr.write(f"{self.command} {p}\n")
    do_GET = respond
    do_POST = respond
    def log_message(self, *a): pass
http.server.HTTPServer(('127.0.0.1', 18765), H).serve_forever()
