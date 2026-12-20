#!/usr/bin/env python3
"""Reference outputs for the basenc extras (spec card §2.1).

base58/base36: the input as one big-endian number, every leading zero byte
becoming one `1`/`0`. basE91: a straight port of Joachim Henke's reference C
`basE91_encode`/`basE91_decode` — the same algorithm the Python `base91`
package ports. Run this file to check the vectors the Rust codec and the
golden cases are tested against (Ascii85 and RFC 1924 base85 come straight
from Python's `base64` module: `a85encode`/`a85decode` with `adobe=True`,
`b85encode`/`b85decode`).
"""

BASE58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
BASE36 = "0123456789abcdefghijklmnopqrstuvwxyz"
BASE91 = (
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"
    "!#$%&()*+,./:;<=>?@[]^_`{|}~\""
)


def bignum_encode(data: bytes, alphabet: str, zero: str) -> str:
    zeros = len(data) - len(data.lstrip(b"\x00"))
    n = int.from_bytes(data, "big")
    digits = ""
    while n:
        n, r = divmod(n, len(alphabet))
        digits = alphabet[r] + digits
    return zero * zeros + digits


def bignum_decode(text: str, alphabet: str, zero: str, upper: bool = False) -> bytes:
    if upper:
        table = {c.lower(): i for i, c in enumerate(alphabet)}
    else:
        table = {c: i for i, c in enumerate(alphabet)}
    n = 0
    for c in text:
        n = n * len(alphabet) + table[c.lower() if upper else c]
    zeros = len(text) - len(text.lstrip(zero))
    body = n.to_bytes((n.bit_length() + 7) // 8, "big") if n else b""
    return bytes(zeros) + body


def base91_encode(data: bytes) -> str:
    # Reference algorithm: accumulate 8 bits at a time, emit 13 or 14 bits
    # as two alphabet symbols whenever more than 13 bits are held.
    b = n = 0
    out = []
    for c in data:
        b |= c << n
        n += 8
        if n > 13:
            v = b & 8191
            if v > 88:
                b >>= 13
                n -= 13
            else:
                v = b & 16383
                b >>= 14
                n -= 14
            out.append(BASE91[v % 91])
            out.append(BASE91[v // 91])
    if n:
        out.append(BASE91[b % 91])
        if n > 7 or b > 90:
            out.append(BASE91[b // 91])
    return "".join(out)


def base91_decode(text: str) -> bytes:
    table = {c: i for i, c in enumerate(BASE91)}
    v, b, n = -1, 0, 0
    out = bytearray()
    for ch in text:
        if ch not in table:
            continue  # non-alphabet bytes are skipped, as the reference does
        c = table[ch]
        if v < 0:
            v = c
        else:
            v += c * 91
            b |= v << n
            n += 13 if (v & 8191) > 88 else 14
            while n > 7:
                out.append(b & 255)
                b >>= 8
                n -= 8
            v = -1
    if v + 1:
        out.append((b | v << n) & 255)
    return bytes(out)


def main() -> None:
    # Vectors the Rust codec (`applets/basenc/src/upstream/`) and the golden
    # cases are tested against; cross-checked against the Python `base91`
    # port and GNU-free references named in the spec card.
    assert bignum_encode(b"hello world", BASE58, "1") == "StV1DL6CwTryKyV"
    assert bignum_encode(b"\x00\x00\x61", BASE58, "1") == "112g"
    assert bignum_encode(b"\x00\x00", BASE58, "1") == "11"
    assert bignum_decode("StV1DL6CwTryKyV", BASE58, "1") == b"hello world"
    assert bignum_encode(b"hello", BASE36, "0") == "5pzcszu7"
    assert bignum_decode("5PZCSZU7", BASE36, "0", upper=True) == b"hello"

    assert base91_encode(b"foobar") == "dr/2s)uC"
    assert base91_encode(b"f") == "LB"
    assert base91_encode(b"fo") == "drD"
    assert base91_encode(b"foo") == "dr.J"
    assert base91_encode(b"foob") == "dr/2Y"
    assert base91_encode(b"fooba") == "dr/2s)A"
    assert base91_encode(b"hello world") == "TPwJh>Io2Tv!lE"
    assert base91_decode("dr/2s)uC") == b"foobar"
    assert base91_decode("TPwJh>Io2Tv!lE") == b"hello world"

    # Round trips over every length up to 64, with pseudo-random bytes.
    import random

    rng = random.Random(20260613)
    for length in range(65):
        data = bytes(rng.randrange(256) for _ in range(length))
        assert base91_decode(base91_encode(data)) == data, length
        assert bignum_decode(
            bignum_encode(data, BASE58, "1"), BASE58, "1"
        ) == data, length

    print("encodings.py: all vectors OK")


if __name__ == "__main__":
    main()
