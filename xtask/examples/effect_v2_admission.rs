// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::print_stdout)]
//! Asks the public compiler for its static minimum budget of an `echo.dpo@2`
//! effect program under the shared-read schedule (`edict.core-cost/v2`),
//! through the checked provider package (echo#1016, amblicit#341). The
//! packaged `echo.dpo@2` profile pins Echo's `/v3` intrinsics catalog, whose
//! `effectCostRule` templates the compiler evaluates for each effect.
//!
//! The program is compiled with a budget of one step and one byte, so the
//! compiler refuses it and reports the minimum it needs. The minimum is then
//! given back as the budget, and one unit below on each axis, and each
//! outcome is printed. At the minimum the whole build passes, Echo's packaged
//! lowerer and verifier included; one unit below, the compiler refuses with
//! `InvalidBound`. The package built at the minimum is written to
//! `checked-package.hex`, which is what `effect_program_judgment.rs` judges.
//!
//! Usage (any `edict-effect-*` fixture of `warp-core`, or a `*-source`
//! directory under `edict-effect-v2-admission`, as `--fixtures`, whose
//! `source/` holds the authored lawpack, application and program):
//!
//! ```text
//! cargo run -p xtask --example effect_v2_admission -- \
//!   --compiler <amblicit 2b09e4ab or later> \
//!   --provider schemas/edict-provider/package/v1 \
//!   --fixtures crates/warp-core/tests/fixtures/edict-effect-closure-read \
//!   --work-root <new directory> \\
//!   [--old-provider <predecessor provider package> \\
//!    --expect-refusal <KIND>:<FAILURE>@<FIELD>[#<ROLE>][,...]]
//! ```
//!
//! `--expect-refusal` names the refusal the predecessor control must give:
//! the diagnostic kind, then every validation failure in the CLI's report as
//! its kind, field and, when the failure carries one, role. A predecessor
//! refused for any other reason fails the control (echo#1322).
//!
//! Nothing here rewrites a fixture.
use anyhow::{bail, ensure, Context, Result};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

struct Arguments {
    compiler: PathBuf,
    provider: PathBuf,
    fixtures: PathBuf,
    work_root: PathBuf,
    /// The provider one generation behind `provider`. When given, it must
    /// refuse the program built at the compiler's minimum cleanly (Echo
    /// ruling C010 requirement 3, amended 2026-12-03).
    old_provider: Option<PathBuf>,
    /// The refusal the predecessor must give; required with `old_provider`.
    expected_refusal: Option<ExpectedRefusal>,
}

/// The refusal a predecessor control must give: one diagnostic of `kind`
/// whose validation report lists exactly `failures`.
#[derive(Debug)]
struct ExpectedRefusal {
    kind: String,
    failures: Vec<ExpectedFailure>,
}

/// One validation failure the expected refusal's report must list.
#[derive(Debug)]
struct ExpectedFailure {
    kind: String,
    field: String,
    role: Option<String>,
}

impl ExpectedRefusal {
    /// Parses `KIND:FAILURE@FIELD[#ROLE][,FAILURE@FIELD[#ROLE]...]`.
    fn parse(text: &str) -> Result<Self> {
        let (kind, failures) = text
            .split_once(':')
            .context("--expect-refusal needs KIND:FAILURE@FIELD[#ROLE][,...]")?;
        ensure!(!kind.is_empty(), "--expect-refusal names no kind");
        let failures = failures
            .split(',')
            .map(|failure| {
                let (kind, rest) = failure
                    .split_once('@')
                    .with_context(|| format!("{failure:?} needs FAILURE@FIELD"))?;
                let (field, role) = match rest.split_once('#') {
                    Some((field, role)) => (field, Some(role.to_owned())),
                    None => (rest, None),
                };
                ensure!(
                    !kind.is_empty() && !field.is_empty(),
                    "{failure:?} needs a failure kind and a field"
                );
                Ok(ExpectedFailure {
                    kind: kind.to_owned(),
                    field: field.to_owned(),
                    role,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            kind: kind.to_owned(),
            failures,
        })
    }

    /// The failure as the CLI's validation report prints it.
    fn rendered(failure: &ExpectedFailure) -> String {
        let role = failure
            .role
            .as_ref()
            .map_or_else(|| "None".to_owned(), |role| format!("Some({role:?})"));
        format!(
            "ProviderInvocationValidationFailure {{ kind: {}, field: {:?}, role: {role},",
            failure.kind, failure.field
        )
    }
}

fn arguments() -> Result<Arguments> {
    let mut values = std::collections::BTreeMap::new();
    let mut raw = std::env::args().skip(1);
    while let Some(flag) = raw.next() {
        let value = raw
            .next()
            .with_context(|| format!("{flag} needs a value"))?;
        ensure!(
            values.insert(flag.clone(), PathBuf::from(value)).is_none(),
            "{flag} given twice"
        );
    }
    let mut take = |flag: &str| {
        values
            .remove(flag)
            .with_context(|| format!("missing {flag}"))
    };
    let parsed = Arguments {
        compiler: take("--compiler")?,
        provider: take("--provider")?,
        fixtures: take("--fixtures")?,
        work_root: take("--work-root")?,
        old_provider: values.remove("--old-provider"),
        expected_refusal: values
            .remove("--expect-refusal")
            .map(|text| ExpectedRefusal::parse(&text.to_string_lossy()))
            .transpose()?,
    };
    ensure!(
        parsed.old_provider.is_some() == parsed.expected_refusal.is_some(),
        "--old-provider and --expect-refusal go together"
    );
    ensure!(values.is_empty(), "unknown arguments: {values:?}");
    Ok(parsed)
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let length = fs::metadata(path)
        .with_context(|| format!("cannot stat {}", path.display()))?
        .len();
    ensure!(length <= MAX_FILE_BYTES, "{} is too large", path.display());
    fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

struct Build {
    exit_code: i32,
    diagnostics: Vec<serde_json::Value>,
}

fn build(compiler: &Path, root: &Path, document: &str) -> Result<Build> {
    let temporary = root.join("temporary");
    fs::create_dir_all(&temporary)?;
    let mut child = Command::new(compiler)
        .current_dir(root)
        .env("TMPDIR", &temporary)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("cannot start {}", compiler.display()))?;
    let settings = serde_json::json!({
        "schema": "edict.compiler.settings/v1",
        "type": "compilerSettings",
        "operation": "build",
        document: format!("edict.{document}.json"),
    });
    child
        .stdin
        .take()
        .context("compiler stdin")?
        .write_all(format!("{settings}\n").as_bytes())?;
    let output = child.wait_with_output()?;
    let exit_code = output.status.code().context("compiler was terminated")?;
    let mut diagnostics = Vec::new();
    for stream in [&output.stdout, &output.stderr] {
        for line in String::from_utf8_lossy(stream).lines() {
            if line.trim().is_empty() {
                continue;
            }
            let event: serde_json::Value = serde_json::from_str(line)
                .with_context(|| format!("compiler emitted a non-JSON line: {line}"))?;
            if event["type"] == "diagnostic" {
                diagnostics.push(event);
            }
        }
    }
    Ok(Build {
        exit_code,
        diagnostics,
    })
}

/// The program compiled with `budget` (steps, allocated bytes).
fn compile(
    arguments: &Arguments,
    lawpack: &serde_json::Value,
    budget: (u64, u64),
    label: &str,
) -> Result<Build> {
    compile_through(arguments, &arguments.provider, lawpack, budget, label)
}

fn compile_through(
    arguments: &Arguments,
    provider: &Path,
    lawpack: &serde_json::Value,
    budget: (u64, u64),
    label: &str,
) -> Result<Build> {
    let source = arguments.fixtures.join("source");
    let root = arguments.work_root.join(label);
    let mut lawpack = lawpack.clone();
    let budgets = lawpack["lawpack"]["targetAdapters"][0]["budgets"]
        .as_object_mut()
        .context("lawpack budgets")?;
    ensure!(budgets.len() == 1, "exactly one lawpack budget");
    for entry in budgets.values_mut() {
        entry["maxSteps"] = budget.0.into();
        entry["maxAllocatedBytes"] = budget.1.into();
    }
    let lawpack_root = root.join("lawpack");
    fs::create_dir_all(&lawpack_root)?;
    fs::write(
        lawpack_root.join("edict.lawpack.json"),
        serde_json::to_vec_pretty(&lawpack)?,
    )?;
    let built = build(&arguments.compiler, &lawpack_root, "lawpack")?;
    ensure!(
        built.exit_code == 0,
        "lawpack refused: {:?}",
        built.diagnostics
    );
    let vendor = lawpack["outputDirectory"]
        .as_str()
        .context("lawpack outputDirectory")?;
    let pin = String::from_utf8(read(&lawpack_root.join(vendor).join("manifest.sha256"))?)?
        .trim()
        .to_owned();
    let document = &lawpack["lawpack"];
    let import = format!(
        "use lawpack {}@{} digest \"",
        document["id"].as_str().context("lawpack id")?,
        document["version"].as_str().context("lawpack version")?
    );
    let programs: Vec<_> = fs::read_dir(&source)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "edict")
        })
        .collect();
    let [program] = programs.as_slice() else {
        bail!("expected one authored program, found {programs:?}");
    };
    let authored = String::from_utf8(read(program)?)?;
    let start = authored.find(&import).context("lawpack import")? + import.len();
    let end = start + authored[start..].find('"').context("digest end")?;
    let pinned = format!("{}{pin}{}", &authored[..start], &authored[end..]);

    let app = root.join("application");
    fs::create_dir_all(app.join("src"))?;
    fs::write(app.join("src/Program.edict"), pinned)?;
    copy_tree(&lawpack_root.join(vendor), &app.join(vendor))?;
    copy_tree(provider, &app.join("provider"))?;
    let mut application: serde_json::Value =
        serde_json::from_slice(&read(&source.join("edict.application.json"))?)?;
    application["coreCostSchedule"] = "edict.core-cost/v2".into();
    // The compiler reads the effect cost templates only from the catalog an
    // application names under `target.pureIntrinsics`, and that block needs
    // at least one required pure intrinsic; without it the effects are
    // charged Amblicit's generic effect charge. Name the packaged `/v3`
    // catalog and one intrinsic it declares, which these programs never call.
    if application["target"].get("pureIntrinsics").is_none() {
        application["target"]["pureIntrinsics"] = serde_json::json!({
            "catalog": "generated/resources/resource.target-intrinsics-3.cbor",
            "required": [{
                "coordinate": "echo.dpo@2.slotEdgeId",
                "contractVersion": "echo.content-address/v1",
            }],
        });
    }
    fs::write(
        app.join("edict.application.json"),
        serde_json::to_vec_pretty(&application)?,
    )?;
    build(&arguments.compiler, &app, "application")
}

/// The package a build writes, relative to its work directory.
const PACKAGE: &str = "application/application-output/executable-operation-package.cbor";

/// A below-minimum control is the compiler's `InvalidBound` refusal of the
/// shared-read budget: it exits nonzero, every diagnostic is `InvalidBound`
/// (besides the CLI's own `ApplicationCompilationFailed` summary),
/// one reports exactly the `minimum` work, that work exceeds `budget` on the
/// lowered axis only, and no package was written.
fn below_minimum_refusal(
    built: &Build,
    minimum: (u64, u64),
    budget: (u64, u64),
    package_written: bool,
) -> Result<()> {
    ensure!(built.exit_code != 0, "the compiler admitted it");
    ensure!(!package_written, "a refused build wrote a package");
    ensure!(
        !built.diagnostics.is_empty()
            && built
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic["kind"] == "InvalidBound"
                    // The CLI's own summary of a failed application build.
                    || (diagnostic["kind"] == "ApplicationCompilationFailed"
                        && diagnostic["stage"] == "cli")),
        "the refusal is not InvalidBound alone: {}",
        summary(built)
    );
    let reported =
        reported_minimum(built).with_context(|| format!("no reported work: {}", summary(built)))?;
    ensure!(
        reported == minimum,
        "the refusal reports {reported:?}, not the minimum {minimum:?}"
    );
    let over_steps = reported.0 > budget.0;
    let over_bytes = reported.1 > budget.1;
    ensure!(
        over_steps != over_bytes,
        "the refusal must exceed exactly one axis: {reported:?} against {budget:?}"
    );
    Ok(())
}

/// The message of the compiler's shared-read budget refusal
/// (`shared_read_budgets_fit` at the pinned compiler).
const BUDGET_MESSAGE: (&str, &str, &str) = (
    "shared-read Core work steps=",
    ", allocatedBytes=",
    " exceeds operation budget",
);

/// The (steps, bytes) the compiler reports it needs: read only from the
/// message of an `InvalidBound` diagnostic in exactly the budget refusal's
/// form.
fn reported_minimum(built: &Build) -> Option<(u64, u64)> {
    built.diagnostics.iter().find_map(|diagnostic| {
        if diagnostic["kind"] != "InvalidBound" {
            return None;
        }
        let message = diagnostic["message"].as_str()?;
        let (prefix, separator, suffix) = BUDGET_MESSAGE;
        let (steps, bytes) = message
            .strip_prefix(prefix)?
            .strip_suffix(suffix)?
            .split_once(separator)?;
        Some((steps.parse().ok()?, bytes.parse().ok()?))
    })
}

fn summary(built: &Build) -> String {
    format!(
        "exit {} {}",
        built.exit_code,
        serde_json::Value::Array(built.diagnostics.clone())
    )
}

/// A clean, typed refusal before admission: nonzero exit, every diagnostic
/// names a kind, at least one beyond the CLI's own summary, and no package;
/// and the refusal is the expected one: a diagnostic of the expected kind
/// whose validation report lists exactly the expected failures.
fn predecessor_refusal(
    built: &Build,
    package_written: bool,
    expected: &ExpectedRefusal,
) -> Result<()> {
    ensure!(built.exit_code != 0, "the predecessor provider accepted it");
    ensure!(!package_written, "a refused build wrote a package");
    let kinds: Vec<&str> = built
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic["kind"].as_str().unwrap_or_default())
        .collect();
    ensure!(
        !kinds.is_empty() && kinds.iter().all(|kind| !kind.is_empty()),
        "the refusal is not typed: {}",
        summary(built)
    );
    ensure!(
        kinds
            .iter()
            .any(|kind| *kind != "ApplicationCompilationFailed"),
        "only the CLI summary, no typed refusal: {kinds:?}"
    );
    let matches = |diagnostic: &serde_json::Value| {
        let message = diagnostic["message"].as_str().unwrap_or_default();
        diagnostic["kind"] == expected.kind.as_str()
            && message
                .matches("ProviderInvocationValidationFailure {")
                .count()
                == expected.failures.len()
            && expected
                .failures
                .iter()
                .all(|failure| message.contains(&ExpectedRefusal::rendered(failure)))
    };
    ensure!(
        built.diagnostics.iter().any(matches),
        "the refusal is not the expected {expected:?}: {}",
        summary(built)
    );
    Ok(())
}

fn main() -> Result<()> {
    let arguments = arguments()?;
    ensure!(
        !arguments.work_root.exists(),
        "select a new work directory; existing evidence is preserved"
    );
    fs::create_dir_all(&arguments.work_root)?;
    let lawpack: serde_json::Value = serde_json::from_slice(&read(
        &arguments.fixtures.join("source/edict.lawpack.json"),
    )?)?;

    let probe = compile(&arguments, &lawpack, (1, 1), "probe")?;
    println!("EFFECT_V2_PROBE {}", summary(&probe));
    // A literal-bound loop is refused before costing when its iteration
    // count alone exceeds the step budget, so probe again with a step budget
    // the loop check passes and one byte.
    let Some((steps, bytes)) = reported_minimum(&probe).or_else(|| {
        let wide = compile(&arguments, &lawpack, (1 << 20, 1), "wide-probe").ok()?;
        println!("EFFECT_V2_WIDE_PROBE {}", summary(&wide));
        reported_minimum(&wide)
    }) else {
        bail!("the compiler reported no minimum");
    };
    println!("EFFECT_V2_COMPILER_MINIMUM {steps} {bytes}");
    for (label, budget) in [
        ("steps-below", (steps - 1, bytes)),
        ("bytes-below", (steps, bytes - 1)),
        ("at-minimum", (steps, bytes)),
    ] {
        let built = compile(&arguments, &lawpack, budget, label)?;
        println!("EFFECT_V2_{label} {}", summary(&built));
        if label == "at-minimum" {
            // The minimum is exact only if the compiler admits it ...
            ensure!(
                built.exit_code == 0,
                "the compiler refused at {label} {budget:?}: {}",
                summary(&built)
            );
        } else {
            // ... and refuses one unit below on either axis for that axis's
            // budget alone, writing no package.
            let package = arguments.work_root.join(label).join(PACKAGE);
            below_minimum_refusal(&built, (steps, bytes), budget, package.exists())
                .with_context(|| format!("the {label} control {budget:?}"))?;
        }
    }
    if let Some(old_provider) = &arguments.old_provider {
        // The predecessor control: the provider one generation behind refuses
        // the same program at the same budget with a clean, typed refusal
        // before admission. The stage that refuses is not asserted.
        let label = "old-provider-at-minimum";
        let built = compile_through(&arguments, old_provider, &lawpack, (steps, bytes), label)?;
        println!("EFFECT_V2_{label} {}", summary(&built));
        let written = arguments.work_root.join(label).join(PACKAGE).exists();
        let expected = arguments
            .expected_refusal
            .as_ref()
            .context("--old-provider needs --expect-refusal")?;
        predecessor_refusal(&built, written, expected)
            .with_context(|| format!("the {label} control"))?;
        println!("EFFECT_V2_PREDECESSOR_REFUSAL_OK");
    }
    let package = read(&arguments.work_root.join("at-minimum").join(PACKAGE))?;
    fs::write(
        arguments.work_root.join("checked-package.hex"),
        format!("{}\n", hex::encode(package)),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{below_minimum_refusal, predecessor_refusal, Build, ExpectedRefusal};

    fn refused(diagnostic: serde_json::Value) -> Build {
        Build {
            exit_code: 1,
            diagnostics: vec![diagnostic],
        }
    }

    fn bound(steps: u64, bytes: u64) -> serde_json::Value {
        serde_json::json!({
            "type": "diagnostic",
            "kind": "InvalidBound",
            "message": format!(
                "shared-read Core work steps={steps}, allocatedBytes={bytes} exceeds operation budget"
            ),
        })
    }

    #[test]
    fn the_budget_refusal_on_the_lowered_axis_is_the_control() {
        let built = refused(bound(10, 20));
        below_minimum_refusal(&built, (10, 20), (9, 20), false).expect("steps below");
        below_minimum_refusal(&built, (10, 20), (10, 19), false).expect("bytes below");
    }

    // Calibration: each control failing for another reason fails the example.
    #[test]
    fn a_control_failing_for_another_reason_is_refused() {
        let other = refused(serde_json::json!({
            "type": "diagnostic",
            "kind": "ProviderInvocationFailed",
            "message": "steps=10, allocatedBytes=20",
        }));
        assert!(below_minimum_refusal(&other, (10, 20), (9, 20), false).is_err());
        let mut mixed = refused(bound(10, 20));
        mixed
            .diagnostics
            .push(serde_json::json!({"kind": "ArtifactInvalid"}));
        assert!(below_minimum_refusal(&mixed, (10, 20), (9, 20), false).is_err());
        let admitted = Build {
            exit_code: 0,
            diagnostics: Vec::new(),
        };
        assert!(below_minimum_refusal(&admitted, (10, 20), (9, 20), false).is_err());
        assert!(below_minimum_refusal(&refused(bound(10, 20)), (10, 20), (9, 20), true).is_err());
        assert!(below_minimum_refusal(&refused(bound(11, 20)), (10, 20), (9, 20), false).is_err());
        assert!(below_minimum_refusal(&refused(bound(10, 20)), (10, 20), (9, 19), false).is_err());
        // A diagnostic of another kind whose context names `InvalidBound`
        // and carries the figures is not the budget refusal.
        let mentions = refused(serde_json::json!({
            "type": "diagnostic",
            "kind": "Other",
            "context": "InvalidBound",
            "message": "shared-read Core work steps=10, allocatedBytes=20 exceeds operation budget",
        }));
        assert!(below_minimum_refusal(&mentions, (10, 20), (9, 20), false).is_err());
        // The figures come from the budget diagnostic's message, not from
        // anywhere else in the record.
        let elsewhere = refused(serde_json::json!({
            "type": "diagnostic",
            "kind": "InvalidBound",
            "context": "steps=10, allocatedBytes=20",
            "message": "effect cost templates are unestablished or exceed the operation budget",
        }));
        assert!(below_minimum_refusal(&elsewhere, (10, 20), (9, 20), false).is_err());
    }

    /// The C010 arm-payload control's refusal, as the CLI reports it.
    fn schema_mismatch() -> serde_json::Value {
        serde_json::json!({
            "type": "diagnostic",
            "kind": "InvalidProviderInvocation",
            "message": "provider lowering request validation failed: ProviderInvocationValidationReport { status: Invalid, failures: [ProviderInvocationValidationFailure { kind: ArtifactSchemaMismatch, field: \"core.artifact\", role: None, obligation: \"x\" }, ProviderInvocationValidationFailure { kind: ArtifactSchemaMismatch, field: \"semantic_inputs.artifact.artifact\", role: Some(\"06-target-ir\"), obligation: \"x\" }] }",
        })
    }

    /// The expectation the witness script passes for the arm-payload control.
    fn expected() -> ExpectedRefusal {
        ExpectedRefusal::parse(
            "InvalidProviderInvocation:ArtifactSchemaMismatch@core.artifact,\
             ArtifactSchemaMismatch@semantic_inputs.artifact.artifact#06-target-ir",
        )
        .expect("expectation parses")
    }

    #[test]
    fn the_predecessor_schema_refusal_is_the_control() {
        predecessor_refusal(&refused(schema_mismatch()), false, &expected())
            .expect("schema mismatch");
    }

    // Calibration (echo#1322): a predecessor refused for a reason other than
    // the changed rule, such as a malformed lawpack, is not the control.
    #[test]
    fn a_predecessor_refused_for_another_reason_is_not_the_control() {
        let malformed = refused(serde_json::json!({
            "type": "diagnostic",
            "kind": "LawpackInvalid",
            "message": "edict.lawpack.json: expected an object",
        }));
        assert!(predecessor_refusal(&malformed, false, &expected()).is_err());
        // The right kind with a failure on another field, a missing role, or
        // an extra failure is not the control either.
        for (from, to) in [
            ("\"core.artifact\"", "\"core.lawpack\""),
            ("Some(\"06-target-ir\")", "None"),
            (
                "] }",
                ", ProviderInvocationValidationFailure { kind: Other, field: \"x\", role: None, obligation: \"x\" }] }",
            ),
        ] {
            let mut other = schema_mismatch();
            let message = other["message"].as_str().expect("message").replace(from, to);
            other["message"] = serde_json::Value::String(message);
            assert!(
                predecessor_refusal(&refused(other), false, &expected()).is_err(),
                "{from} -> {to}"
            );
        }
        // A refusal that wrote a package is not clean.
        assert!(predecessor_refusal(&refused(schema_mismatch()), true, &expected()).is_err());
    }
}
