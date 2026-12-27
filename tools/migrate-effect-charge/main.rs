// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Extract historical terminal charges from EOACT004 records and EATT0001 attempts.
//! Build separately with rustc --edition=2021 main.rs and pass a record path.
//! This extractor does not authenticate the record or replay the Action.

mod attempt;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historical_max_remains_ambiguous() {
        // Identical output from both #1379 cases at dbb4b2109.
        let bytes = include_bytes!("historical.bin");
        assert_eq!(
            decode(bytes),
            Some(("ambyte-tariff/3", Reading::AmbiguousMax))
        );
        for end in 0..bytes.len() {
            assert_eq!(decode(&bytes[..end]), None);
        }
        let mut exact = *bytes;
        exact[309..317].copy_from_slice(&37u64.to_le_bytes());
        assert_eq!(
            decode(&exact),
            Some(("ambyte-tariff/3", Reading::Exact(37)))
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Reading {
    Exact(u64),
    AmbiguousMax,
}

fn number(input: &mut &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(input.split_off(..8)?.try_into().ok()?))
}

fn string<'a>(input: &mut &'a [u8]) -> Option<&'a str> {
    let size = usize::try_from(number(input)?).ok()?;
    std::str::from_utf8(input.split_off(..size)?).ok()
}

fn decode(bytes: &[u8]) -> Option<(&str, Reading)> {
    let mut input = bytes.strip_prefix(b"EOACT004")?;
    input.split_off(..64)?; // submission and ingress
    input = input.strip_prefix(&[11])?;
    let (arm, tariff, reading) = effect(&mut input)?;
    match (input.split_off_first()?, input.len()) {
        (1, 152) if arm != 7 => Some((tariff, reading)),
        (2, 120) if arm != 1 => Some((tariff, reading)),
        _ => None,
    }
}

fn effect<'a>(input: &mut &'a [u8]) -> Option<(u8, &'a str, Reading)> {
    input.split_off(..120)?; // invocation and admission evidence
    let arm = *input.split_off_first()?;
    match arm {
        1 => {
            input.split_off(..96)?;
        }
        2 => {
            string(input)?;
        }
        3 => {
            let stage = *input.split_off_first()?;
            string(input)?;
            match (stage, *input.split_off_first()?) {
                (1 | 3, 0) => (),
                (2, 1) => {
                    input.split_off(..68)?;
                }
                _ => return None,
            }
        }
        4 | 7 => {
            input.split_off_first()?;
            string(input)?;
        }
        5 => {
            input.split_off(..16)?;
        }
        6 => (),
        8 => {
            input.split_off(..32)?;
        }
        _ => return None,
    }
    let tariff = string(input)?;
    let reading = match number(input)? {
        u64::MAX => Reading::AmbiguousMax,
        value => Reading::Exact(value),
    };
    Some((arm, tariff, reading))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("expected a historical record path")?;
    let bytes = std::fs::read(path)?;
    if bytes.starts_with(b"EATT0001") {
        let charges = attempt::decode(&bytes).ok_or("invalid historical attempt")?;
        for charge in charges {
            println!("{charge:?}");
        }
        return Ok(());
    }
    let (tariff, reading) = decode(&bytes).ok_or("invalid historical effect record")?;
    println!("{tariff:?} {reading:?}");
    Ok(())
}
