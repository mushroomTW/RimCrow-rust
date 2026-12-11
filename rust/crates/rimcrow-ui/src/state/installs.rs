//! 模組安裝相關的路徑與輸入解析（SteamCMD、Git、zip 共用）。

use super::RimCrowState;
use std::path::PathBuf;

impl RimCrowState {
    /// 模組庫目錄：設定值優先，否則用原版預設 `data/mods`。
    pub fn effective_library_dir(&self) -> Option<PathBuf> {
        let configured = self.settings.general.library_mods_dir.trim();
        if !configured.is_empty() {
            return Some(PathBuf::from(configured));
        }
        self.paths.as_ref().map(|p| p.default_library_mods_dir())
    }

    /// SteamCMD 目錄：設定值優先，否則用原版預設 `tools/steamcmd`。
    pub fn effective_steamcmd_dir(&self) -> Option<PathBuf> {
        let configured = self.settings.general.steamcmd_dir.trim();
        if !configured.is_empty() {
            return Some(PathBuf::from(configured));
        }
        self.paths.as_ref().map(|p| p.default_steamcmd_dir())
    }
}

/// 從輸入中取出所有工坊 ID（純數字或含 `id=` 的網址，以空白、逗號或換行分隔），保序去重。
pub fn parse_workshop_ids(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in raw.split(|c: char| c.is_whitespace() || c == ',' || c == '，' || c == ';') {
        let t = token.trim();
        let id = if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) {
            Some(t.to_string())
        } else {
            t.find("id=").map(|pos| {
                t[pos + 3..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
            })
        };
        if let Some(id) = id
            && !id.is_empty()
            && !out.contains(&id)
        {
            out.push(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ids_and_urls() {
        assert_eq!(
            parse_workshop_ids(
                "123, https://steamcommunity.com/sharedfiles/filedetails/?id=456&x=1\n123 abc"
            ),
            vec!["123", "456"]
        );
    }
}
