"""tests/test_json_codec.py module."""

from codec_base import CodecBase
from jsoncodec.codec import JsonCodec


class TestJson(CodecBase):
    codec = JsonCodec
