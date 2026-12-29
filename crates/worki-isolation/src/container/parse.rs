use super::*;

/// `sbx ls --json`: a list of `{name, status, workspaces:[…]}` (sbx 0.51 and later), or the same
/// list under `sandboxes` (earlier versions).
pub(super) fn parse_sbx_listing(json: &str) -> Result<Vec<Listed>> {
    let value: Value = serde_json::from_str(json).context("unexpected `sbx ls --json` output")?;
    let sandboxes = match &value {
        Value::Array(list) => list,
        Value::Object(o) if o.is_empty() => return Ok(Vec::new()),
        _ => value["sandboxes"].as_array().ok_or_else(|| {
            anyhow::anyhow!("`sbx ls --json` prints a format this version of worki doesn't know")
        })?,
    };
    sandboxes
        .iter()
        .map(|s| {
            Ok(Listed {
                name: s["name"]
                    .as_str()
                    .ok_or_else(|| {
                        anyhow::anyhow!("`sbx ls --json` lists sandboxes without a name field")
                    })?
                    .to_owned(),
                running: s["status"].as_str() == Some("running"),
                workdir: s["workspaces"][0]
                    .as_str()
                    .map(|w| PathBuf::from(w.split(':').next().unwrap_or(w))),
            })
        })
        .collect()
}

/// sbx's answer when its global network policy hasn't been set up yet.
pub(super) fn policy_missing(text: &str) -> bool {
    text.contains("policy has not been initialized")
}

pub(super) fn no_policy() -> anyhow::Error {
    anyhow::anyhow!(
        "Docker (sbx) needs a network policy before the first sandbox: open Isolation and use \
         Set up on the network policy check, or run `sbx policy init balanced`"
    )
}

/// The engine refused to create an environment because one with that name exists: sbx says
/// "already exists", Docker and Podman "is already in use".
pub(super) fn already_exists(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}");
    text.contains("already exists") || text.contains("is already in use")
}

/// What worki runs sbx with, as `(subcommand, flags it passes)`. The doctor checks the
/// installed sbx still offers each, since sbx changes its command line between releases.
pub(super) const SBX_USES: &[(&[&str], &[&str])] = &[
    (&["create"], &["--name", "--pull", "--template", "--env"]),
    (&["exec"], &["--interactive", "--tty", "--workdir", "--env"]),
    (&["ls"], &["--json"]),
    (&["rm"], &["--force"]),
    (&["stop"], &[]),
    (&["template", "ls"], &["--json"]),
    (&["template", "rm"], &["--force"]),
    (&["template", "save"], &[]),
    (&["policy", "ls"], &[]),
    (&["policy", "init"], &[]),
    (&["settings", "get"], &[]),
    (&["settings", "set"], &[]),
];

/// The flags of `uses` that `help` (a subcommand's `--help` output) doesn't mention.
pub(super) fn missing_flags<'a>(help: &str, uses: &[&'a str]) -> Vec<&'a str> {
    uses.iter()
        .copied()
        .filter(|flag| {
            !help
                .split(|c: char| c.is_whitespace() || c == ',' || c == '=')
                .any(|word| word == *flag)
        })
        .collect()
}

/// `docker ps --format json` prints one object per line with `Names` as a string and `Labels` as
/// `k=v,k=v`; `podman ps --format json` prints an array with `Names` as a list and `Labels` as an
/// object. Both are accepted.
pub(super) fn parse_ps_listing(text: &str) -> Result<Vec<Listed>> {
    let trimmed = text.trim();
    let items: Vec<Value> = if trimmed.is_empty() {
        Vec::new()
    } else if trimmed.starts_with('[') {
        serde_json::from_str(trimmed).context("unexpected `ps --format json` output")?
    } else {
        trimmed
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?
    };
    Ok(items
        .iter()
        .filter_map(|c| {
            let name = match &c["Names"] {
                Value::String(s) => s.split(',').next()?.to_owned(),
                Value::Array(a) => a.first()?.as_str()?.to_owned(),
                _ => return None,
            };
            let state = c["State"].as_str().unwrap_or_default().to_ascii_lowercase();
            let workdir = match &c["Labels"] {
                Value::Object(m) => m
                    .get("worki.workdir")
                    .and_then(Value::as_str)
                    .map(PathBuf::from),
                Value::String(s) => s
                    .split(',')
                    .find_map(|kv| kv.strip_prefix("worki.workdir="))
                    .map(PathBuf::from),
                _ => None,
            };
            Some(Listed {
                name,
                running: state == "running",
                workdir,
            })
        })
        .collect())
}

/// `container ls --format json`: a list of `{id, configuration: {id, labels}, status}`, where
/// `status` is `{state}` since 1.x and a plain string before.
pub(super) fn parse_apple_listing(text: &str) -> Result<Vec<Listed>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let items: Vec<Value> =
        serde_json::from_str(trimmed).context("unexpected `container ls --format json` output")?;
    Ok(items
        .iter()
        .filter_map(|c| {
            let config = &c["configuration"];
            let name = config["id"].as_str().or(c["id"].as_str())?.to_owned();
            let state = c["status"]["state"]
                .as_str()
                .or(c["status"].as_str())
                .unwrap_or_default();
            let workdir = config["labels"]["worki.workdir"]
                .as_str()
                .map(PathBuf::from);
            Some(Listed {
                name,
                running: state.eq_ignore_ascii_case("running"),
                workdir,
            })
        })
        .collect())
}

/// `container image ls --format json`: a list of `{configuration: {name, creationDate},
/// variants: [{size}]}`. Dates are RFC 3339, or seconds since 2001 from older versions.
pub(super) fn parse_apple_image_listing(text: &str) -> Vec<Template> {
    const SINCE_2001: i64 = 978_307_200;
    let Ok(items) = serde_json::from_str::<Vec<Value>>(text.trim()) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|i| {
            let config = &i["configuration"];
            let name = config["name"].as_str()?.to_owned();
            let created = match &config["creationDate"] {
                Value::String(s) => parse_created(s),
                Value::Number(n) => n.as_f64().map(|s| s as i64 + SINCE_2001),
                _ => None,
            };
            let size = i["variants"]
                .as_array()
                .map(|v| v.iter().filter_map(|v| v["size"].as_u64()).sum())
                .filter(|&s| s > 0);
            Some(Template {
                name,
                created,
                size,
            })
        })
        .collect()
}

const SBX_ASSEMBLED: &str = "sandbox-kit-assembled:";

/// sbx's cached copies of the snapshot `tag`, which keep its disk space in use after it is
/// removed. None while another snapshot has the same content.
pub(super) fn sbx_cached_copies(json: &str, tag: &str) -> Vec<String> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(json).unwrap_or_default();
    let images: Vec<(&str, String)> = entries
        .iter()
        .filter_map(|e| {
            let name = format!("{}:{}", e["repository"].as_str()?, e["tag"].as_str()?);
            Some((e["id"].as_str()?, short_image_name(&name)))
        })
        .collect();
    let tag = short_image_name(tag);
    let Some((id, _)) = images.iter().find(|(_, name)| *name == tag) else {
        return Vec::new();
    };
    let (copies, others): (Vec<String>, Vec<String>) = images
        .iter()
        .filter(|(other, name)| other == id && *name != tag)
        .map(|(_, name)| name.clone())
        .partition(|name| name.starts_with(SBX_ASSEMBLED));
    if others.is_empty() {
        copies
    } else {
        Vec::new()
    }
}

/// Images sbx keeps for itself in its template list: kits assembled onto a base or snapshot (a
/// cache), and Docker's base images.
pub(super) fn sbx_internal(tag: &str) -> bool {
    [SBX_ASSEMBLED, "docker/sandbox-templates:"]
        .iter()
        .any(|repo| tag.starts_with(repo))
}

/// `docker.io/library/app:1` and `localhost/app:1` are the same image as `app:1`.
pub fn short_image_name(tag: &str) -> String {
    let tag = tag.strip_prefix("docker.io/").unwrap_or(tag);
    let tag = tag.strip_prefix("library/").unwrap_or(tag);
    let tag = tag.strip_prefix("localhost/").unwrap_or(tag);
    if tag.contains(':') || tag.contains('@') {
        tag.to_owned()
    } else {
        format!("{tag}:latest")
    }
}

/// Tags from `sbx template ls --json`, with when they were created (Unix seconds) when listed:
/// a list (or `{"templates"|"images": [...]}`) of entries with `repository` and `tag`, a `tags`
/// list, or a single `tag`/`name`/`reference`.
pub(super) fn parse_template_listing(json: &str) -> Vec<Template> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let entries = match &value {
        serde_json::Value::Array(a) => a.clone(),
        serde_json::Value::Object(o) => ["templates", "images", "items"]
            .iter()
            .find_map(|k| o.get(*k).and_then(|v| v.as_array()).cloned())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let value = |e: &serde_json::Value, keys: &[&str]| {
        e.as_object().and_then(|o| {
            o.iter()
                .find(|(k, _)| keys.iter().any(|w| k.eq_ignore_ascii_case(w)))
                .map(|(_, v)| v.clone())
        })
    };
    let field = |e: &serde_json::Value, keys: &[&str]| {
        value(e, keys).and_then(|v| v.as_str().map(str::to_owned))
    };
    let mut tags = Vec::new();
    for e in &entries {
        let created = value(e, &["created", "createdAt", "created_at"]).and_then(|v| match v {
            serde_json::Value::Number(n) => n.as_i64(),
            serde_json::Value::String(s) => parse_created(&s),
            _ => None,
        });
        let size = value(e, &["size"]).and_then(|v| match v {
            serde_json::Value::Number(n) => n.as_u64(),
            serde_json::Value::String(s) => parse_size(&s),
            _ => None,
        });
        let template = |name: String| Template {
            name,
            created,
            size,
        };
        if let Some(list) = value(e, &["tags"]).and_then(|v| v.as_array().cloned()) {
            tags.extend(
                list.iter()
                    .filter_map(|t| t.as_str())
                    .map(|t| template(t.to_owned())),
            );
        } else if let (Some(repo), Some(tag)) =
            (field(e, &["repository", "repo"]), field(e, &["tag"]))
        {
            tags.push(template(format!("{repo}:{tag}")));
        } else if let Some(tag) = field(e, &["tag", "name", "reference", "ref"]) {
            tags.push(template(tag));
        } else if let Some(tag) = e.as_str() {
            tags.push(template(tag.to_owned()));
        }
    }
    tags.retain(|t| !t.name.is_empty() && !t.name.contains("<none>"));
    tags
}

/// Bytes from the sizes Docker and Podman print: `590MB`, `4.02GB`, `1.1 kB` (powers of 1000).
pub(super) fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let split = text.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let (number, unit) = text.split_at(split);
    let number: f64 = number.parse().ok()?;
    let factor = match unit.trim().to_ascii_uppercase().as_str() {
        "B" => 1e0,
        "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    Some((number * factor).round() as u64)
}

/// Unix seconds from the dates engines print: `2026-11-04 10:12:00 +0100 CET` (Docker,
/// Podman), `2026-11-04T10:12:00.5Z` or `…+01:00` (RFC 3339).
pub(super) fn parse_created(text: &str) -> Option<i64> {
    let text = text.trim();
    let num = |s: &str| s.parse::<i64>().ok();
    let (date, rest) = text.split_at_checked(10)?;
    let mut ymd = date.split('-').map(num);
    let (y, m, d) = (ymd.next()??, ymd.next()??, ymd.next()??);
    let rest = rest.strip_prefix([' ', 'T'])?;
    let (time, zone) = rest.split_at_checked(8)?;
    let mut hms = time.split(':').map(num);
    let (h, min, sec) = (hms.next()??, hms.next()??, hms.next()??);
    let zone = zone
        .trim_start_matches(|c: char| c == '.' || c.is_ascii_digit())
        .trim_start();
    let offset = if zone.starts_with('Z') || zone.is_empty() {
        0
    } else {
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let digits: String = zone[1..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == ':')
            .filter(char::is_ascii_digit)
            .collect();
        if digits.len() != 4 {
            return None;
        }
        sign * (num(&digits[..2])? * 3600 + num(&digits[2..])? * 60)
    };
    // Days from 1970-01-01 to the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + min * 60 + sec - offset)
}
