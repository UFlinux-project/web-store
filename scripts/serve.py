"""Serve the local build with Cloudflare Pages' extensionless HTML routes."""

from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit


class PagesHandler(SimpleHTTPRequestHandler):
    def translate_path(self, request_path):
        path = Path(super().translate_path(request_path))
        if not urlsplit(request_path).path.endswith("/") and not path.exists():
            html = path.with_name(path.name + ".html")
            if html.is_file():
                return str(html)
        return str(path)


if __name__ == "__main__":
    dist = Path(__file__).resolve().parents[1] / "dist"
    with ThreadingHTTPServer(("", 8080), partial(PagesHandler, directory=dist)) as server:
        server.serve_forever()
