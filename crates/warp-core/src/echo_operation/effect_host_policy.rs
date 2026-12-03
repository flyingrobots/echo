// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The host policy an effect package is installed under (ruling C023): what
//! an effect evaluation in a Tick takes from the installed admission policy.
//! The aperture and the range edge types come from the selected keys; the
//! range-edge cap, the absent-node type and the evaluation limits come from
//! here. An installed effect without this policy is refused in the Tick.

use super::*;
use crate::edict_pure::EvaluationLimits;

/// Effect-evaluation parameters of an installed admission policy.
#[derive(Clone, Copy, Debug)]
pub struct EchoOperationEffectHostPolicyV1 {
    max_range_edges: u64,
    absent_node_type: crate::TypeId,
    limits: EvaluationLimits,
}

impl PartialEq for EchoOperationEffectHostPolicyV1 {
    fn eq(&self, other: &Self) -> bool {
        self.absent_node_type == other.absent_node_type && self.numbers() == other.numbers()
    }
}

impl Eq for EchoOperationEffectHostPolicyV1 {}

const FIELDS: [&str; 7] = [
    "absent_node_type",
    "max_allocated_bytes",
    "max_input_bytes",
    "max_output_bytes",
    "max_package_bytes",
    "max_range_edges",
    "max_steps",
];

impl EchoOperationEffectHostPolicyV1 {
    /// Names the range-edge cap, the type that authorizes an absent aperture
    /// node, and the evaluation limits.
    #[must_use]
    pub const fn new(
        max_range_edges: u64,
        absent_node_type: crate::TypeId,
        limits: EvaluationLimits,
    ) -> Self {
        Self {
            max_range_edges,
            absent_node_type,
            limits,
        }
    }

    /// Maximum outgoing edges one range read may deliver.
    #[must_use]
    pub const fn max_range_edges(&self) -> u64 {
        self.max_range_edges
    }

    /// Type that authorizes an absent aperture node.
    #[must_use]
    pub const fn absent_node_type(&self) -> crate::TypeId {
        self.absent_node_type
    }

    /// Evaluation limits.
    #[must_use]
    pub const fn limits(&self) -> EvaluationLimits {
        self.limits
    }

    fn numbers(&self) -> [u64; 6] {
        [
            self.limits.max_allocated_bytes,
            self.limits.max_input_bytes as u64,
            self.limits.max_output_bytes,
            self.limits.max_package_bytes as u64,
            self.max_range_edges,
            self.limits.max_steps,
        ]
    }

    pub(super) fn hash_into(&self, hasher: &mut Hasher) {
        hasher.update(b"effect-host:v1\0");
        hasher.update(&self.absent_node_type.0);
        for value in self.numbers() {
            hasher.update(&value.to_le_bytes());
        }
    }

    pub(super) fn to_value(self) -> CanonicalValueV1 {
        let [allocated, input, output, package, edges, steps] = self.numbers();
        map_value([
            ("absent_node_type", hash_value(self.absent_node_type.0)),
            ("max_allocated_bytes", uint_value(allocated)),
            ("max_input_bytes", uint_value(input)),
            ("max_output_bytes", uint_value(output)),
            ("max_package_bytes", uint_value(package)),
            ("max_range_edges", uint_value(edges)),
            ("max_steps", uint_value(steps)),
        ])
    }

    pub(super) fn from_value(
        value: CanonicalValueV1,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        let mut fields = exact_text_map(value, &FIELDS)?;
        let size = |value: u64| {
            usize::try_from(value).map_err(|_| invalid_structure("limit must fit in usize"))
        };
        Ok(Self {
            absent_node_type: crate::TypeId(take_hash(&mut fields, "absent_node_type")?),
            max_range_edges: take_u64(&mut fields, "max_range_edges")?,
            limits: EvaluationLimits {
                max_package_bytes: size(take_u64(&mut fields, "max_package_bytes")?)?,
                max_input_bytes: size(take_u64(&mut fields, "max_input_bytes")?)?,
                max_steps: take_u64(&mut fields, "max_steps")?,
                max_allocated_bytes: take_u64(&mut fields, "max_allocated_bytes")?,
                max_output_bytes: take_u64(&mut fields, "max_output_bytes")?,
            },
        })
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "test code fails loudly")]
mod tests {
    use super::*;

    fn policy() -> EchoOperationEffectHostPolicyV1 {
        EchoOperationEffectHostPolicyV1::new(
            8,
            crate::TypeId([0x44; 32]),
            EvaluationLimits {
                max_package_bytes: 1 << 20,
                max_input_bytes: 4096,
                max_steps: 10_000,
                max_allocated_bytes: 1 << 16,
                max_output_bytes: 4096,
            },
        )
    }

    fn base() -> EchoOperationAdmissionPolicy {
        EchoOperationAdmissionPolicy::exact(
            [1; 32],
            "op",
            [2; 32],
            EchoOperationBudgetV1::new(10, 10, 10),
        )
    }

    #[test]
    fn the_effect_host_policy_round_trips_and_changes_the_identity() {
        let with = base().with_effect_host_policy(policy());
        assert_ne!(with.identity(), base().identity());
        let decoded =
            EchoOperationAdmissionPolicy::from_value(with.to_value()).expect("round trip");
        assert_eq!(decoded, with);
        assert_eq!(decoded.effect_host_policy(), Some(&policy()));
    }

    #[test]
    fn a_policy_without_it_keeps_its_encoding() {
        let decoded =
            EchoOperationAdmissionPolicy::from_value(base().to_value()).expect("round trip");
        assert_eq!(decoded.effect_host_policy(), None);
        assert_eq!(decoded.identity(), base().identity());
    }
}
