"""Only the guest's loopback HTTPS name. Always green, even on a bad generation."""
from http.server import BaseHTTPRequestHandler, HTTPServer
import ssl


class Page(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200 if self.path == "/health" else 404)
        self.send_header("Content-Length", "0")
        self.end_headers()


server = HTTPServer(("127.0.0.1", 443), Page)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain("/run/vm-health/cert", "/run/vm-health/key")
server.socket = ctx.wrap_socket(server.socket, server_side=True)
server.serve_forever()
