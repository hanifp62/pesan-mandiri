#!/usr/bin/env python3
"""Builds the 5.9 upload probe files (WP-QA test tooling; standard library only).

Usage: python3 -I make-upload-files.py <base.jpg> <out_dir>

Writes into <out_dir>:
  ok.jpg          the base JPEG unchanged (control)
  polyglot.jpg    the base JPEG with an HTML/JS/PHP payload in a COM segment and after EOI
  oversize.jpg    a 4,000,000-byte file that starts with the base JPEG (over the 3 MB limit)
  bomb.png        a valid 67-byte PNG whose IHDR claims 50000 x 50000 pixels
  wide.png        a valid PNG of 4097 x 1 pixels (just over the 4096 limit)
  gif.gif         a 1 x 1 GIF89a (type not on the 5.9 list)
  svg.svg         an SVG with a script element
  html.html       an HTML page (sent with Content-Type image/jpeg)
  fakejpeg.jpg    JPEG magic bytes followed by garbage (not decodable)
  webp-fake.webp  a RIFF....WEBP header with a broken body
The marker ZXPOLY777 appears in every payload, so its absence from a served file proves the
re-encode dropped it.
"""
import struct
import sys
import zlib

base_path, out = sys.argv[1], sys.argv[2]
base = open(base_path, "rb").read()
assert base[:3] == b"\xff\xd8\xff", "base must be a JPEG"
payload = (b"<html><script>alert('ZXPOLY777')</script><?php system($_GET['c']); ?>"
           b"<svg onload=alert('ZXPOLY777')></svg></html>")


def w(name, data):
    with open(f"{out}/{name}", "wb") as fh:
        fh.write(data)


w("ok.jpg", base)
com = b"\xff\xfe" + struct.pack(">H", len(payload) + 2) + payload
w("polyglot.jpg", base[:2] + com + base[2:] + payload)
w("oversize.jpg", base + b"\x00" * (4_000_000 - len(base)))


def png(width, height, rows):
    def chunk(kind, data):
        c = kind + data
        return struct.pack(">I", len(data)) + c + struct.pack(">I", zlib.crc32(c) & 0xFFFFFFFF)
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0)  # 8-bit grayscale
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(rows))
            + chunk(b"IEND", b""))


w("bomb.png", png(50000, 50000, b"\x00"))
w("wide.png", png(4097, 1, b"\x00" + b"\x80" * 4097))
w("gif.gif", b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,"
  b"\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;" + b"<!--ZXPOLY777-->")
w("svg.svg", b'<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg"><script>alert("ZXPOLY777")</script></svg>')
w("html.html", b"<!doctype html><title>x</title>" + payload)
w("fakejpeg.jpg", b"\xff\xd8\xff\xe0" + b"ZXPOLY777 not an image " * 40)
w("webp-fake.webp", b"RIFF" + struct.pack("<I", 30) + b"WEBPVP8 " + b"ZXPOLY777 broken body")
print("ok")
