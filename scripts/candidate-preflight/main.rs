// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Read-only activation diagnostic. No result grants merge authority.
use std::process::{Command, ExitCode};
#[cfg(test)]
mod tests;

const TARGETS: [&str; 2] = ["main", "promotion-queue"];
const RULES: &str = r#"
if type != "array" then error("invalid rules") else . end
| [.[] | select(.type=="required_status_checks") | .parameters] as $required
| if ($required|length) != 1 or ($required[0].strict_required_status_checks_policy|type) != "boolean"
  or ($required[0].required_status_checks|type) != "array"
  or ($required[0].required_status_checks|length) == 0
  then error("missing or ambiguous required checks")
  else "strict \($required[0].strict_required_status_checks_policy) queue \(any(.[]; .type=="merge_queue"))" end
"#;

fn read(path: &str, filter: &str) -> Option<String> {
    let output = Command::new("gh")
        .args(["api", "--method", "GET", path, "--jq", filter])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

struct Report {
    message: String,
    unavailable: bool,
}
impl Report {
    fn code(&self) -> u8 {
        if self.unavailable {
            1
        } else {
            2
        }
    }
}

fn inspect(target: &str, owner: Option<&str>, rules: Option<&str>) -> Report {
    let fields = rules
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>();
    let (
        Some(owner @ ("User" | "Organization")),
        ["strict", strict @ ("true" | "false"), "queue", queue @ ("true" | "false")],
    ) = (owner, fields.as_slice())
    else {
        return Report {
            message: format!("{target}: BLOCKED, ownership or required rules unavailable"),
            unavailable: true,
        };
    };
    let availability = if owner == "User" {
        "user-owned repository ineligible for GitHub merge queue"
    } else {
        "queue eligibility requires verification"
    };
    Report{message:format!("{target}: BLOCKED, strict={strict}, merge_queue={queue}, {availability}. No verified protected binding of base, head and checked tree. Both race refusals required."),unavailable:false}
}

fn main() -> ExitCode {
    let owner = read("repos/flyingrobots/echo", ".owner.type");
    let mut code = 2;
    for target in TARGETS {
        let rules = read(
            &format!("repos/flyingrobots/echo/rules/branches/{target}"),
            RULES,
        );
        let report = inspect(target, owner.as_deref(), rules.as_deref());
        println!("{}", report.message);
        code = code.min(report.code());
    }
    ExitCode::from(code)
}
