// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

#[test]
fn checkpoint_round_trip() {
    use echo_wasm_abi::codec::{decode_from_bytes, encode_to_vec};
    use generated::{Checkpoint, CheckpointReason};
    use CheckpointReason::{Autosave, Export, Import, ManualSave, RetentionBoundary};

    // Pin declaration order independently of the emitted Rust discriminants.
    for (tag, reason) in [
        (0u8, ManualSave),
        (1, Autosave),
        (2, RetentionBoundary),
        (3, Export),
        (4, Import),
    ] {
        let checkpoint = Checkpoint { reason };
        let bytes = encode_to_vec(&checkpoint).unwrap();
        assert_eq!(bytes, u32::from(tag).to_le_bytes());
        assert_eq!(decode_from_bytes::<Checkpoint>(&bytes).unwrap(), checkpoint);

        #[cfg(feature = "cbor")]
        {
            let bytes = minicbor::to_vec(reason).unwrap();
            assert_eq!(bytes, [tag]);
            assert_eq!(
                minicbor::decode::<CheckpointReason>(&bytes).unwrap(),
                reason
            );
        }
    }
}
