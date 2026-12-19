"""Check idle recorder connections before using them after a proxy restart."""
from sqlalchemy.engine import CreateEnginePlugin


class RecorderPool(CreateEnginePlugin):
    def __init__(self, url, kwargs):
        kwargs["pool_pre_ping"] = True

    def update_url(self, url):
        return url
