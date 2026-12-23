"""Independent RFC 8785 (JSON Canonicalization Scheme) serializer using the Python 3 standard library."""

from __future__ import annotations

import math
from collections.abc import Mapping, Sequence
from typing import cast

_SIMPLE_ESCAPES: dict[str, str] = {
    '"': '\\"',
    "\\": "\\\\",
    "\b": "\\b",
    "\t": "\\t",
    "\n": "\\n",
    "\f": "\\f",
    "\r": "\\r",
}


def _encode_string(text: str) -> str:
    """Serialize a string per RFC 8785 section 3.2.2.2."""
    parts: list[str] = ['"']
    for ch in text:
        code = ord(ch)
        if 0xD800 <= code <= 0xDFFF:
            raise ValueError(f"lone UTF-16 surrogate U+{code:04X} is not valid JSON")
        escaped = _SIMPLE_ESCAPES.get(ch)
        if escaped is not None:
            parts.append(escaped)
        elif code < 0x20:
            parts.append(f"\\u{code:04x}")
        else:
            parts.append(ch)
    parts.append('"')
    return "".join(parts)


def _encode_float(value: float) -> str:
    """Serialize an IEEE-754 double per RFC 8785 section 3.2.2.3 (ECMAScript Number::toString)."""
    if not math.isfinite(value):
        raise ValueError(
            f"non-finite float {value!r} cannot be serialized in RFC 8785 JCS"
        )
    if value == 0.0:
        return "0"

    sign = "-" if value < 0.0 else ""
    raw = repr(abs(value)).lower()

    if "e" in raw:
        mantissa, exp_text = raw.split("e", 1)
        exp = int(exp_text)
    else:
        mantissa = raw
        exp = 0

    if "." in mantissa:
        int_part, frac_part = mantissa.split(".", 1)
        digits_raw = int_part + frac_part
        dot_pos = len(int_part)
    else:
        digits_raw = mantissa
        dot_pos = len(mantissa)

    stripped_leading = digits_raw.lstrip("0")
    leading_zeros = len(digits_raw) - len(stripped_leading)
    digits = stripped_leading.rstrip("0")
    if not digits:
        return "0"

    n = dot_pos - leading_zeros + exp
    k = len(digits)

    if k <= n <= 21:
        formatted = digits + ("0" * (n - k))
    elif 0 < n <= 21:
        formatted = f"{digits[:n]}.{digits[n:]}"
    elif -6 < n <= 0:
        formatted = f"0.{'0' * (-n)}{digits}"
    else:
        exponent = n - 1
        exp_sign = "+" if exponent >= 0 else "-"
        if k == 1:
            formatted = f"{digits}e{exp_sign}{abs(exponent)}"
        else:
            formatted = f"{digits[0]}.{digits[1:]}e{exp_sign}{abs(exponent)}"

    return f"{sign}{formatted}"


def _encode_mapping(mapping: Mapping[object, object]) -> str:
    """Serialize a JSON object with keys sorted by UTF-16 code unit order (RFC 8785 section 3.2.3)."""
    entries: list[tuple[bytes, str, object]] = []
    for key, val in mapping.items():
        if not isinstance(key, str):
            raise TypeError(f"JSON object keys must be str, got {type(key).__name__}")
        entries.append((key.encode("utf-16-be"), key, val))
    entries.sort(key=lambda item: item[0])
    encoded_pairs = [
        f"{_encode_string(key)}:{canonicalize(val)}" for _, key, val in entries
    ]
    return "{" + ",".join(encoded_pairs) + "}"


def _encode_sequence(items: Sequence[object]) -> str:
    """Serialize a JSON array preserving element order."""
    return "[" + ",".join(canonicalize(item) for item in items) + "]"


def canonicalize(value: object) -> str:
    """Serialize a JSON-compatible Python value into an RFC 8785 canonical JSON string."""
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, int):
        return str(value)
    if isinstance(value, float):
        return _encode_float(value)
    if isinstance(value, str):
        return _encode_string(value)
    if isinstance(value, Mapping):
        # The encoder checks each key before treating it as text.
        return _encode_mapping(cast(Mapping[object, object], value))
    if isinstance(value, (list, tuple)):
        # Both accepted containers expose a read-only sequence of arbitrary items.
        return _encode_sequence(cast(Sequence[object], value))
    raise TypeError(f"unsupported JSON value type: {type(value).__name__}")


def canonicalize_bytes(value: object) -> bytes:
    """Serialize a JSON-compatible Python value into UTF-8 RFC 8785 canonical JSON bytes."""
    return canonicalize(value).encode("utf-8")
