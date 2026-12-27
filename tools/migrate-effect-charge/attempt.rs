// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

#[cfg(test)]
mod tests {
    use super::*;

    // TRAIN 815074fcd, an_aborted_effect_round_trips_inside_an_attempt_record.
    const RECORD: &[u8; 849] = include_bytes!("attempt.bin");

    #[test]
    fn pending_peer_has_no_charge() {
        let expected = MemberCharge {
            index: 0,
            submission: &[1; 32],
            ingress: &[1; 32],
            invocation: &[0x44; 32],
            tariff: "ambyte-tariff/3",
            reading: Reading::Exact(37),
        };
        assert_eq!(decode(RECORD), Some(vec![expected.clone()]));
        let mut bytes = *RECORD;
        bytes[467..475].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(
            decode(&bytes),
            Some(vec![MemberCharge {
                reading: Reading::AmbiguousMax,
                ..expected
            }])
        );
    }

    #[test]
    fn pending_peer_can_precede_the_violator() {
        let mut bytes = *RECORD;
        bytes[296..441].copy_from_slice(&RECORD[672..817]);
        // Keep the member prefixes and indexes in ingress order.
        bytes[605..817].copy_from_slice(&RECORD[296..508]);
        bytes[441..605].copy_from_slice(&RECORD[508..672]);
        assert_eq!(
            decode(&bytes),
            Some(vec![MemberCharge {
                index: 1,
                submission: &[2; 32],
                ingress: &[2; 32],
                invocation: &[0x44; 32],
                tariff: "ambyte-tariff/3",
                reading: Reading::Exact(37)
            }])
        );
    }

    #[test]
    fn require_complete_framing_before_returning_any_member() {
        assert!(decode(RECORD).is_some());
        for end in 0..RECORD.len() {
            assert_eq!(decode(&RECORD[..end]), None, "prefix {end}");
        }
        let mut bytes = RECORD.to_vec();
        bytes.push(0);
        assert_eq!(decode(&bytes), None);
        let mut bytes = *RECORD;
        bytes[508] = 0;
        assert_eq!(decode(&bytes), None);
        let mut bytes = *RECORD;
        bytes[296] = 12;
        assert_eq!(decode(&bytes), None);
    }
}

use super::{effect, number, string, Reading};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MemberCharge<'a> {
    index: u32,
    submission: &'a [u8; 32],
    ingress: &'a [u8; 32],
    invocation: &'a [u8; 32],
    tariff: &'a str,
    reading: Reading,
}

fn word(input: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(input.split_off(..4)?.try_into().ok()?))
}

// Walk the framing, never search opaque output for tag bytes. The binding
// digest is required for framing only. No authenticity or authority follows.
pub(super) fn decode(bytes: &[u8]) -> Option<Vec<MemberCharge<'_>>> {
    let mut input = bytes.strip_prefix(b"EATT0001")?;
    input.split_off(..120)?; // writer head, parent, ticks and sequence
    let count = word(&mut input)?;
    if !(1..=64).contains(&count) {
        return None;
    }
    let mut charges = Vec::new();
    for index in 0..count {
        if word(&mut input)? != index {
            return None;
        }
        let submission = input.split_off(..32)?.try_into().ok()?;
        let ingress = input.split_off(..32)?.try_into().ok()?;
        input.split_off(..96)?; // admission, grant and evaluation basis
        let tag = *input.split_off_first()?;
        if tag == 11 {
            let invocation = input.first_chunk::<32>()?;
            let (arm, tariff, reading) = effect(&mut input)?;
            if arm == 1 {
                return None;
            }
            charges.push(MemberCharge {
                index,
                submission,
                ingress,
                invocation,
                tariff,
                reading,
            });
        } else {
            peer(tag, &mut input)?;
        }
        if matches!(tag, 2..=9 | 11) {
            input.split_off(..32)?; // ticket
            contract(&mut input)?;
        }
    }
    (input.len() == 32).then_some(charges)
}

fn blob(input: &mut &[u8]) -> Option<()> {
    let size = usize::try_from(number(input)?).ok()?;
    input.split_off(..size)?;
    Some(())
}

fn fixed(input: &mut &[u8]) -> Option<()> {
    match input.split_off_first()? {
        1 | 10 => {
            input.split_off_first()?;
        }
        13 => {
            input.split_off(..2)?;
        }
        _ => (),
    }
    input.split_off(..216)?;
    Some(())
}

fn peer(tag: u8, input: &mut &[u8]) -> Option<()> {
    match tag {
        0 if matches!(input.split_off_first()?, 1..=4) => (),
        2 | 4 => fixed(input)?,
        5 => {
            input.split_off(..64)?;
        }
        6 | 7 | 128 => {
            input.split_off(..32)?;
            blob(input)?;
            let coverage = usize::try_from(word(input)?).ok()?.checked_mul(96)?;
            input.split_off(..coverage)?;
        }
        8 => {
            input.split_off(..192)?;
        }
        9 => {
            input.split_off(..32)?;
            violation(input)?;
        }
        129 => match input.split_off_first()? {
            1 => {
                input.split_off(..344)?;
            }
            2 => fixed(input)?,
            _ => return None,
        },
        130 => {
            input.split_off(..120)?;
            blob(input)?;
        }
        _ => return None,
    }
    Some(())
}

fn violation(input: &mut &[u8]) -> Option<()> {
    let size = match input.split_off_first()? {
        1 => 1,
        2 => 120,
        3 => match input.split_off_first()? {
            1..=6 => 0,
            7..=9 => return blob(input),
            _ => return None,
        },
        4 => {
            if *input.split_off_first()? == 6 {
                217
            } else {
                216
            }
        }
        5 => match input.split_off_first()? {
            1 => 16,
            2 => 0,
            _ => return None,
        },
        6 => match input.split_off_first()? {
            1 => 0,
            2 => usize::from(*input.split_off_first()? == 2),
            3 => return blob(input),
            _ => return None,
        },
        _ => return None,
    };
    input.split_off(..size)?;
    Some(())
}

// Retained contract evidence in TRAIN causal_wal.rs.
fn contract(input: &mut &[u8]) -> Option<()> {
    match input.split_off_first()? {
        0 => (),
        1 => {
            input.split_off(..36)?;
            for _ in 0..4 {
                string(input)?;
            }
            for _ in 0..2 {
                word(input)?;
                string(input)?;
            }
            word(input)?;
            if !matches!(input.split_off_first()?, 1 | 2) {
                return None;
            }
        }
        2 => {
            input.split_off(..32)?;
            string(input)?;
            string(input)?;
            word(input)?;
            for _ in 0..4 {
                string(input)?;
            }
            input.split_off(..32)?;
        }
        _ => return None,
    }
    Some(())
}
