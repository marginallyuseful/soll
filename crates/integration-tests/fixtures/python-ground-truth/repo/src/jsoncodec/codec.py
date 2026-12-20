"""src/jsoncodec/codec.py module."""

import json


class JsonCodec:
    @staticmethod
    def enc(value):
        return json.dumps(value)

    @staticmethod
    def dec(text):
        return json.loads(text)
