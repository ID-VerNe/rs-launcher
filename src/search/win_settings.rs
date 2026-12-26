//! Curated Windows Settings (`ms-settings:`) quick entries with Chinese, English, and pinyin
//! keyword matching.

use crate::model::{ResultSource, SearchResult, ShortcutKind};

use super::ranking::match_score;

pub struct WinSettingItem {
    pub name: &'static str,
    pub uri: &'static str,
    pub keywords: &'static [&'static str],
}

/// Common Windows Settings (`ms-settings:`) quick entries with Chinese, English, and pinyin keywords.
pub const WIN_SETTINGS: &[WinSettingItem] = &[
    WinSettingItem {
        name: "显示",
        uri: "ms-settings:display",
        keywords: &[
            "display",
            "screen",
            "resolution",
            "xianshi",
            "pingmu",
            "显示器",
            "分辨率",
            "缩放",
        ],
    },
    WinSettingItem {
        name: "多显示器 / 投影",
        uri: "ms-settings:project",
        keywords: &[
            "monitor",
            "dual",
            "multi",
            "project",
            "duoxianshiqi",
            "touying",
            "外接",
            "扩展屏",
        ],
    },
    WinSettingItem {
        name: "声音",
        uri: "ms-settings:sound",
        keywords: &[
            "sound", "audio", "volume", "speaker", "mic", "shengyin", "yinliang", "音量", "音频",
        ],
    },
    WinSettingItem {
        name: "网络",
        uri: "ms-settings:network",
        keywords: &[
            "network",
            "internet",
            "ethernet",
            "proxy",
            "vpn",
            "wangluo",
            "以太网",
            "代理",
        ],
    },
    WinSettingItem {
        name: "WLAN",
        uri: "ms-settings:network-wifi",
        keywords: &["wifi", "wi-fi", "wlan", "wireless", "wuxian", "无线"],
    },
    WinSettingItem {
        name: "蓝牙",
        uri: "ms-settings:bluetooth",
        keywords: &["bluetooth", "bt", "device", "lanya", "蓝牙设备"],
    },
    WinSettingItem {
        name: "应用",
        uri: "ms-settings:appsfeatures",
        keywords: &[
            "apps",
            "features",
            "uninstall",
            "programs",
            "yingyong",
            "xiezai",
            "卸载",
        ],
    },
    WinSettingItem {
        name: "存储",
        uri: "ms-settings:storagesense",
        keywords: &[
            "storage", "disk", "space", "cleanup", "cunchu", "cipan", "磁盘", "空间",
        ],
    },
    WinSettingItem {
        name: "Windows 更新",
        uri: "ms-settings:windowsupdate",
        keywords: &[
            "update",
            "windows update",
            "patch",
            "gengxin",
            "系统更新",
            "补丁",
        ],
    },
    WinSettingItem {
        name: "个性化",
        uri: "ms-settings:personalization",
        keywords: &[
            "personalization",
            "wallpaper",
            "background",
            "gexinghua",
            "bizhi",
            "壁纸",
            "背景",
        ],
    },
    WinSettingItem {
        name: "主题",
        uri: "ms-settings:themes",
        keywords: &["theme", "themes", "zhuti", "外观"],
    },
    WinSettingItem {
        name: "任务栏",
        uri: "ms-settings:taskbar",
        keywords: &["taskbar", "tray", "renwulan", "托盘"],
    },
    WinSettingItem {
        name: "时间与语言",
        uri: "ms-settings:dateandtime",
        keywords: &[
            "time", "date", "clock", "language", "region", "shijian", "yuyan", "日期", "时区",
        ],
    },
    WinSettingItem {
        name: "电源",
        uri: "ms-settings:powersleep",
        keywords: &[
            "power", "sleep", "battery", "dianyuan", "xiumian", "睡眠", "电池",
        ],
    },
    WinSettingItem {
        name: "辅助功能",
        uri: "ms-settings:easeofaccess",
        keywords: &["accessibility", "ease of access", "fuzhugongneng", "无障碍"],
    },
    WinSettingItem {
        name: "隐私",
        uri: "ms-settings:privacy",
        keywords: &["privacy", "permission", "security", "yinsi", "权限", "安全"],
    },
    WinSettingItem {
        name: "系统信息",
        uri: "ms-settings:about",
        keywords: &[
            "about",
            "system info",
            "specs",
            "version",
            "guanyu",
            "xitongxinxi",
            "关于",
            "配置",
        ],
    },
    WinSettingItem {
        name: "默认应用",
        uri: "ms-settings:defaultapps",
        keywords: &["default", "default apps", "morenyingyong", "默认程序"],
    },
    WinSettingItem {
        name: "键盘",
        uri: "ms-settings:keyboard",
        keywords: &["keyboard", "typing", "jianpan", "输入"],
    },
    WinSettingItem {
        name: "鼠标",
        uri: "ms-settings:mousetouchpad",
        keywords: &["mouse", "touchpad", "cursor", "shubiao", "触控板", "指针"],
    },
];

/// Returns matching Windows Settings entries for a non-empty query.
pub fn matching_settings(query: &str) -> Vec<SearchResult> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let q_lower = trimmed.to_lowercase();
    let terms: Vec<&str> = q_lower.split_whitespace().collect();
    if terms.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for item in WIN_SETTINGS {
        let mut best = match_score(trimmed, item.name, item.uri);
        if best.is_none() {
            let haystack = format!(
                "{} {} {}",
                item.name.to_lowercase(),
                item.uri.to_lowercase(),
                item.keywords.join(" ").to_lowercase()
            );
            if terms.iter().all(|t| haystack.contains(t)) {
                let exact_kw = item
                    .keywords
                    .iter()
                    .any(|k| k.eq_ignore_ascii_case(&q_lower));
                let prefix_kw = item
                    .keywords
                    .iter()
                    .any(|k| k.to_lowercase().starts_with(&q_lower));
                best = Some(if exact_kw {
                    700
                } else if prefix_kw {
                    550
                } else {
                    420
                });
            }
        }
        if let Some(score) = best {
            out.push(SearchResult {
                id: None,
                name: format!("设置 · {}", item.name),
                target: item.uri.to_string(),
                kind: ShortcutKind::Url,
                source: ResultSource::InstalledApp,
                score,
                use_count: 0,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_chinese_english_and_pinyin_keywords() {
        let net = matching_settings("网络");
        assert!(net.iter().any(|r| r.target == "ms-settings:network"));

        let display = matching_settings("显示");
        assert!(display.iter().any(|r| r.target == "ms-settings:display"));

        let bt = matching_settings("bluetooth");
        assert!(bt.iter().any(|r| r.target == "ms-settings:bluetooth"));

        let upd = matching_settings("update");
        assert!(upd.iter().any(|r| r.target == "ms-settings:windowsupdate"));

        let wlan = matching_settings("wlan");
        assert!(wlan.iter().any(|r| r.target == "ms-settings:network-wifi"));

        let pinyin = matching_settings("lanya");
        assert!(pinyin.iter().any(|r| r.target == "ms-settings:bluetooth"));
    }

    #[test]
    fn empty_or_unrelated_query_returns_no_settings() {
        assert!(matching_settings("").is_empty());
        assert!(matching_settings("   ").is_empty());
        assert!(matching_settings("nonexistent_xyz_setting").is_empty());
    }
}
