// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

export const CURRENT_WASM_ABI_EXPORTS = Object.freeze([
  'init',
  'dispatch_intent',
  'dispatch_control_intent_trusted',
  'dispatch_optic_intent',
  'observe_optic',
  'observe',
  'observe_neighborhood_site',
  'observe_neighborhood_core',
  'compare_settlement',
  'plan_settlement',
  'settle_strand',
  'get_registry_info',
  'scheduler_status',
  'get_codec_id',
  'get_registry_version',
  'get_schema_sha256_hex',
]);

// Exports of the off-by-default `trusted-edit-host` demo build. Not part of
// the published ABI; the published package is built with `engine` only.
export const TRUSTED_EDIT_HOST_EXPORTS = [
  'witness_committing_tick',
  'edit_open',
  'edit_close',
  'edit_propose',
  'edit_read',
  'edit_history',
];
