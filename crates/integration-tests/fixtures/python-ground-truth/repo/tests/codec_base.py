"""tests/codec_base.py module."""

class CodecBase:
    def test_roundtrip(self):
        assert self.codec.dec(self.codec.enc(1)) == 1
