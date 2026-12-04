use crate::prelude::Result;
use crate::services::runtime::tasks::{run_cancellable_command, TaskEmitter};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Debug, Clone)]
pub struct WinetrickPreset {
    pub id: String,
    pub name: String,
    pub description: String,
}

pub fn winetrick_presets() -> Vec<WinetrickPreset> {
    vec![
        WinetrickPreset {
            id: "vcrun2012".into(),
            name: "Visual C++ 2012".into(),
            description: "Microsoft Visual C++ 2012 redistributable".into(),
        },
        WinetrickPreset {
            id: "vcrun2022".into(),
            name: "Visual C++ 2015–2022".into(),
            description: "Microsoft Visual C++ 2015–2022 redistributable".into(),
        },
        WinetrickPreset {
            id: "cjkfonts".into(),
            name: "CJK Fonts".into(),
            description: "East Asian & Japanese font bundle".into(),
        },
        WinetrickPreset {
            id: "amstream".into(),
            name: "amstream".into(),
            description: "DirectShow amstream library".into(),
        },
        WinetrickPreset {
            id: "devenum".into(),
            name: "devenum".into(),
            description: "DirectShow device enumerator".into(),
        },
        WinetrickPreset {
            id: "quartz".into(),
            name: "quartz".into(),
            description: "DirectShow quartz runtime".into(),
        },
        WinetrickPreset {
            id: "xact".into(),
            name: "XACT".into(),
            description: "Microsoft XACT audio runtime".into(),
        },
        WinetrickPreset {
            id: "d3dx9".into(),
            name: "DirectX 9".into(),
            description: "d3dx9 helper libraries".into(),
        },
        WinetrickPreset {
            id: "wsh57".into(),
            name: "WSH 5.7 (SRPG Studio)".into(),
            description: "Windows Script Host 5.7 required by SRPG Studio games".into(),
        },
    ]
}

pub fn parse_winetrick_verbs(input: &[String]) -> Result<Vec<String>> {
    let mut seen = HashSet::new();
    let mut verbs = Vec::new();

    for raw in input {
        for token in raw.split_whitespace() {
            let trimmed = token.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.starts_with('-')
                || !trimmed
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            {
                anyhow::bail!("Invalid winetricks verb '{}'", trimmed);
            }
            if seen.insert(trimmed.to_string()) {
                verbs.push(trimmed.to_string());
            }
        }
    }

    Ok(verbs)
}

async fn query_known_winetricks(env: &HashMap<String, String>) -> Option<HashSet<String>> {
    let out = Command::new("winetricks")
        .arg("list-all")
        .envs(env)
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let set: HashSet<String> = stdout
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_string))
        .collect();
    if set.is_empty() {
        None
    } else {
        Some(set)
    }
}

pub async fn install_winetricks(
    env: &HashMap<String, String>,
    input_verbs: &[String],
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<Vec<String>> {
    let verbs = parse_winetrick_verbs(input_verbs)?;
    if verbs.is_empty() {
        return Ok(Vec::new());
    }

    if !crate::services::runtime::command_available_on_path("winetricks") {
        anyhow::bail!(
            "'winetricks' was not found on PATH. Install winetricks (and cabextract) first."
        );
    }

    emitter.log(
        "info",
        format!("Running winetricks -q --unattended {}", verbs.join(" ")),
    );

    let mut args = vec!["-q", "--unattended"];
    let verb_refs: Vec<&str> = verbs.iter().map(String::as_str).collect();
    args.extend(verb_refs);

    run_cancellable_command(Path::new("winetricks"), &args, env, cancel, emitter).await?;

    let persisted = if let Some(known) = query_known_winetricks(env).await {
        let valid: Vec<String> = verbs
            .iter()
            .filter(|v| known.contains(*v))
            .cloned()
            .collect();
        let invalid: Vec<String> = verbs
            .iter()
            .filter(|v| !known.contains(*v))
            .cloned()
            .collect();
        if !invalid.is_empty() {
            emitter.log(
                "warn",
                format!("Skipped recording unrecognized winetricks verbs: {:?}", invalid),
            );
        }
        valid
    } else {
        verbs
    };

    Ok(persisted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_validates_winetrick_verbs() {
        let verbs = parse_winetrick_verbs(&[
            "vcrun2022 cjkfonts".into(),
            "vcrun2022".into(),
            "d3dx9_43".into(),
        ])
        .unwrap();
        assert_eq!(verbs, vec!["vcrun2022", "cjkfonts", "d3dx9_43"]);

        assert!(parse_winetrick_verbs(&["--force".into()]).is_err());
        assert!(parse_winetrick_verbs(&["vcrun2022;rm".into()]).is_err());
        assert!(parse_winetrick_verbs(&["foo/bar".into()]).is_err());
    }
}
