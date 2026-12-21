//! Update check against the GitHub releases of the project. It only asks which versions exist and
//! opens the release page; nothing is downloaded or installed by the app itself.

use serde_json::Value;
use std::cmp::Ordering;

const API: &str = "https://api.github.com/repos/disc0veryHL/captura/releases?per_page=30";
pub const PAGE_PREFIX: &str = "https://github.com/disc0veryHL/captura/";

#[derive(Clone, Debug, PartialEq)]
pub enum State { Idle, Checking, UpToDate, Available { tag: String, url: String }, Failed(String) }

/// `2.1.0-beta.2` -> ([2,1,0], Some(["beta","2"])). A leading `v` is ignored.
fn parse(v: &str) -> Option<([u64; 3], Option<Vec<String>>)> {
    let v = v.trim().trim_start_matches('v');
    let (core, pre) = match v.split_once('-') { Some((c, p)) => (c, Some(p.split('.').map(str::to_string).collect())), None => (v, None) };
    let mut n = core.split('.').map(|x| x.parse::<u64>().ok());
    Some(([n.next()??, n.next()??, n.next()??], pre))
}

/// Semver order: a pre-release is older than its release; pre-release parts compare number-wise when both are numbers.
pub fn cmp(a: &str, b: &str) -> Option<Ordering> {
    let ((na, pa), (nb, pb)) = (parse(a)?, parse(b)?);
    Some(na.cmp(&nb).then_with(|| match (pa, pb) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => {
            for (p, q) in x.iter().zip(&y) {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) { (Ok(i), Ok(j)) => i.cmp(&j), _ => p.cmp(q) };
                if o != Ordering::Equal { return o; }
            }
            x.len().cmp(&y.len())
        }
    }))
}

/// Newest release newer than `current`; pre-releases only count when `beta` is on.
pub fn pick(releases: &Value, current: &str, beta: bool) -> Option<(String, String)> {
    releases.as_array()?.iter()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false) && (beta || !r["prerelease"].as_bool().unwrap_or(false)))
        .filter_map(|r| Some((r["tag_name"].as_str()?.to_string(), r["html_url"].as_str()?.to_string())))
        .filter(|(t, u)| u.starts_with(PAGE_PREFIX) && cmp(t, current) == Some(Ordering::Greater))
        .max_by(|a, b| cmp(&a.0, &b.0).unwrap_or(Ordering::Equal))
}

pub fn check(beta: bool) -> State {
    let run = || -> Result<State, String> {
        let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
        let agent = ureq::AgentBuilder::new().tls_connector(std::sync::Arc::new(tls)).user_agent(concat!("Captura/", env!("CARGO_PKG_VERSION"))).timeout(std::time::Duration::from_secs(15)).build();
        let text = agent.get(API).set("Accept", "application/vnd.github+json").call().map_err(|e| e.to_string())?.into_string().map_err(|e| e.to_string())?;
        let body: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok(match pick(&body, env!("CARGO_PKG_VERSION"), beta) { Some((tag, url)) => State::Available { tag, url }, None => State::UpToDate })
    };
    run().unwrap_or_else(State::Failed)
}

/// Opens a release page in the browser; only pages of this project are accepted.
pub fn open_page(url: &str) {
    if url.starts_with(PAGE_PREFIX) { let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn order() {
        assert_eq!(cmp("2.1.0-beta.1", "2.0.0"), Some(Ordering::Greater));
        assert_eq!(cmp("2.1.0-beta.2", "2.1.0-beta.10"), Some(Ordering::Less));
        assert_eq!(cmp("2.1.0", "2.1.0-beta.9"), Some(Ordering::Greater));
        assert_eq!(cmp("v2.1.0", "2.1.0"), Some(Ordering::Equal));
        assert_eq!(cmp("nonsense", "2.1.0"), None);
    }

    #[test]
    fn beta_flag_decides() {
        let r = json!([
            { "tag_name": "v2.1.0-beta.1", "prerelease": true, "draft": false, "html_url": "https://github.com/disc0veryHL/captura/releases/tag/v2.1.0-beta.1" },
            { "tag_name": "v2.0.0", "prerelease": false, "draft": false, "html_url": "https://github.com/disc0veryHL/captura/releases/tag/v2.0.0" },
            { "tag_name": "v9.9.9", "prerelease": false, "draft": true, "html_url": "https://github.com/disc0veryHL/captura/releases/tag/v9.9.9" },
            { "tag_name": "v8.0.0", "prerelease": false, "draft": false, "html_url": "https://evil.example/x" },
        ]);
        assert_eq!(pick(&r, "2.0.0", false), None);
        assert_eq!(pick(&r, "2.0.0", true).unwrap().0, "v2.1.0-beta.1");
        assert_eq!(pick(&r, "2.1.0-beta.1", true), None);
    }

    /// Network: the real API answers with a parseable list. Run with --ignored.
    #[test]
    #[ignore]
    fn live_api_answers() {
        assert!(!matches!(check(true), State::Failed(_)));
    }
}
