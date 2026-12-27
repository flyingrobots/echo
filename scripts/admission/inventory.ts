// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
import type { Input } from "./verify.ts";
const ambyte = "ambyte-lang/ambyte";
const echo = "flyingrobots/echo";
const fixtures = "tests/edict-provider-host-v1/fixtures/";
const contract = "4805882c69b88cd05141b4ba79b987d358b98b50";
const schema = "schemas/edict-provider/contracts/v1/";
const edict = "7cd8858c577fcfb6a05f0f617dfa821bb183c7df";
function commit(source: string, identity: string): Input {
  return { kind: "commit", source, identity };
}
function copy(
  source: string,
  identity: string,
  path: string,
  digest: string,
): Input {
  return { kind: "copy", source, identity, path, digest };
}
export const inventory: Input[] = [
  {
    kind: "snapshot",
    source: "audited Git tree except inventory",
    path: ".",
    identity:
      "81652649d13ee93d055e628454df1ca20f750e6e6b8880f05366d0475dc8a595",
  },
  {
    kind: "snapshot",
    source: "component scan",
    path: "schemas/edict-provider/components/v1/inputs.paths",
    identity:
      "a697f61591d378c11c13ac61919fa9c5a363b4fa8bb45671c3897b14ddb49707",
  },
  {
    kind: "snapshot",
    source: "Cargo registry checksums including wesley-core 0.3.0-alpha.4",
    path: "Cargo.lock",
    identity:
      "97d93db77199b1426d45af051d01e94bb972ace74f4374b1ce7d5572d2a9fbc5",
  },
  commit(ambyte, "d5f0243864837a69e7ceadd79ad6a1de9e418aec"),
  commit(echo, "fad3e7cff5cc4e7901f83f6f0e94adfe3140bd5e"),
  commit(echo, "a9792ddc4d757a6c01e2e190c41ec9b521706472"),
  commit(echo, "d527f47176d506deae30d3ee4bbf36b924e7bb30"),
  commit(echo, "9141e79519d3fb8253a928c60d6b42cff76b31af"),
  commit(ambyte, "34d56fcb7747a28a14a96fea3f534f3d9b32ed8d"),
  commit(ambyte, "a0542b53161d6eb7f90e1aa2d61368863630daa1"),
  copy(
    ambyte,
    contract,
    schema + "edict-provider-contracts.cddl",
    "642f6cde2e2b23324880e90078a96f2b4fca9989c3e2948e25e08e62f4930624",
  ),
  copy(
    ambyte,
    contract,
    schema + "manifest.json",
    "0e7fa6b143e211b127954d1c98cafe2e78f911d75bca357511a0bb9793fc0fbd",
  ),
  copy(
    ambyte,
    edict,
    fixtures + "edict-7cd8858c/lowerer.component.wasm",
    "bec69c4fa02aa2dfb4f492d4a1c6849ae4ebe81c1725477efb6b0f2e885676aa",
  ),
  copy(
    ambyte,
    edict,
    fixtures + "edict-7cd8858c/malformed-lowerer.component.wasm",
    "dfcd171918373d18b9dff16778e98b7618eeb4ac85976dd7134b9e201562f41b",
  ),
  copy(
    ambyte,
    "2e3f52f9e6d615f96eb594a40126e223a9253d98",
    fixtures + "provider-conformance-v1/source.edict",
    "dd8ac9cd78b852287cfae9d72351a822d03c43625a8b56b02498c5d1dc71a3f4",
  ),
  {
    kind: "gap",
    source: "crates.io archive availability and locked transitive checksums",
    identity: "workspace and witness Cargo.lock files",
  },
  {
    kind: "gap",
    source: "rustup distributions and wasm32-unknown-unknown",
    identity: "1.96.0 and 1.90.0",
  },
  {
    kind: "gap",
    source: "docker.io/library/rust availability",
    identity:
      "sha256:3914072ca0c3b8aad871db9169a651ccfce30cf58303e5d6f2db16d1d8a7e58f",
  },
  {
    kind: "gap",
    source: "workflow tools and runner packages",
    identity: "mutable action tags and apt",
  },
  {
    kind: "gap",
    source: "remaining captured fixtures and historical contract packs",
    identity: "crates/**/fixtures, tests, xtask/tests/fixtures",
  },
];
