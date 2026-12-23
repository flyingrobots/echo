# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""The v1 length branch only. No payload and no digest is emulated.

A v1 commit record has 17 bytes before the payload, 220 bytes of payload and a
digest of 32 bytes. The reader trusts the stored length to find the digest.
"""

past_end = 0
for bit in range(64):
    length = 220 ^ (1 << bit)
    torn = 17 + length + 32 > 269
    past_end += torn
    print(bit, length, "torn tail" if torn else "digest verification")
print(past_end, "of 64 flipped bits end the read before the digest is checked")
