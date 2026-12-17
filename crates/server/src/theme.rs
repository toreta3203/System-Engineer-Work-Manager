//! 화면 색상 테마. 설정 → '화면 색상'에서 고르고 `data_dir/theme.conf` 에 저장한다
//! (PC·폰 모두 같은 테마). 테마별 CSS 변수는 `/static/themes.css` 로 내보낸다.

use std::path::{Path, PathBuf};

pub struct Palette {
    pub bg: &'static str,
    pub panel: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub line: &'static str,
    pub accent: &'static str,
    pub accent_soft: &'static str,
    /// 강조색 버튼 위 글자
    pub on_accent: &'static str,
    pub nav: &'static str,
    pub nav_text: &'static str,
    pub nav_brand: &'static str,
    pub nav_hover: &'static str,
    pub nav_on_bg: &'static str,
    pub nav_on_text: &'static str,
    /// 사이드바와 본문 경계선 (밝은 사이드바일 때만)
    pub nav_edge: &'static str,
    pub code_bg: &'static str,
}

pub struct Theme {
    pub id: &'static str,
    pub light: Palette,
    pub dark: Palette,
    /// 보조 강조색 (경로·코드 이름 등) 밝게 / 어둡게
    pub accent2: (&'static str, &'static str),
}

pub const DEFAULT_THEME: &str = "graphite";
pub const MODES: &[(&str, &str)] = &[("system", "시스템 설정 따름"), ("light", "라이트"), ("dark", "다크")];

pub const THEMES: &[Theme] = &[
    Theme {
        id: "graphite",
        light: Palette {
            bg: "#f5f5f7", panel: "#ffffff", text: "#1d1d1f", muted: "#6b6b72", line: "#dcdce0",
            accent: "#2d63d8", accent_soft: "#e5edfc", on_accent: "#ffffff",
            nav: "#ececef", nav_text: "#3a3a40", nav_brand: "#1d1d1f", nav_hover: "rgba(0,0,0,.05)",
            nav_on_bg: "rgba(0,0,0,.07)", nav_on_text: "#1d1d1f", nav_edge: "#d9d9de", code_bg: "#1c1c1f",
        },
        dark: Palette {
            bg: "#1b1c1f", panel: "#242529", text: "#ececef", muted: "#9d9ea6", line: "#34353a",
            accent: "#7aa2f7", accent_soft: "#26304a", on_accent: "#0f1320",
            nav: "#202125", nav_text: "#d4d5da", nav_brand: "#ffffff", nav_hover: "rgba(255,255,255,.06)",
            nav_on_bg: "rgba(255,255,255,.09)", nav_on_text: "#ffffff", nav_edge: "#2c2d31", code_bg: "#151619",
        },
        accent2: ("#17804f", "#8fd3b6"),
    },
];

/// 어두운 화면 공통 값 (알림·경고·형광펜 등)
const DARK_COMMON: &str = "color-scheme: dark; --warn: #fbbf24; --warn-soft: #422006; --bad: #f87171; --mark: #854d0e; --mark-text: #fff; \
--ok-bg: #052e16; --ok-line: #166534; --ok-fg: #86efac; --bad-bg: #450a0a; --bad-line: #7f1d1d; --shadow: 0 0 0 1px rgba(255,255,255,.04), 0 1px 2px rgba(0,0,0,.35), 0 8px 24px rgba(0,0,0,.22); --scrim: rgba(0,0,0,.5);";

pub fn find(id: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|t| t.id == id)
}

fn vars(p: &Palette) -> String {
    format!(
        "--bg: {}; --panel: {}; --text: {}; --muted: {}; --line: {}; --accent: {}; --accent-soft: {}; --on-accent: {}; \
--nav: {}; --nav-text: {}; --nav-brand: {}; --nav-hover: {}; --nav-on-bg: {}; --nav-on-text: {}; --nav-edge: {}; --code-bg: {};",
        p.bg, p.panel, p.text, p.muted, p.line, p.accent, p.accent_soft, p.on_accent, p.nav, p.nav_text, p.nav_brand,
        p.nav_hover, p.nav_on_bg, p.nav_on_text, p.nav_edge, p.code_bg
    )
}

/// 테마별 CSS. `data-theme` 과 `data-mode` (system/light/dark) 를 함께 본다.
/// 설정 화면의 미리보기 카드도 같은 속성을 달아 실제 색으로 보인다.
pub fn css() -> String {
    let mut s = String::from("/* 자동 생성: crates/server/src/theme.rs */\n:root { color-scheme: light; }\n");
    let mut sys = String::new();
    for t in THEMES {
        let dark = format!("{} --accent-2: {}; {}", vars(&t.dark), t.accent2.1, DARK_COMMON);
        s.push_str(&format!("[data-theme=\"{}\"] {{ {} --accent-2: {}; }}\n", t.id, vars(&t.light), t.accent2.0));
        s.push_str(&format!("[data-theme=\"{}\"][data-mode=\"dark\"] {{ {} }}\n", t.id, dark));
        sys.push_str(&format!("  [data-theme=\"{}\"][data-mode=\"system\"] {{ {} }}\n", t.id, dark));
    }
    s.push_str("@media (prefers-color-scheme: dark) {\n");
    s.push_str(&sys);
    s.push_str("}\n");
    s
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub theme: String,
    pub mode: String,
}

impl Choice {
    pub fn theme(&self) -> &'static Theme {
        find(&self.theme).unwrap_or(&THEMES[0])
    }
}

pub struct ThemeStore {
    path: PathBuf,
}

impl ThemeStore {
    pub fn new(data_dir: &Path) -> Self {
        Self { path: data_dir.join("theme.conf") }
    }

    pub fn get(&self) -> Choice {
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        let val = |k: &str| {
            text.lines().find_map(|l| l.split_once('=').filter(|(a, _)| a.trim() == k).map(|(_, v)| v.trim().to_string()))
        };
        // 색상 테마는 하나뿐이다. 예전에 저장한 테마 값(navy, forest …)은 무시한다.
        let theme = DEFAULT_THEME.to_string();
        let mode = val("mode").filter(|m| MODES.iter().any(|(id, _)| id == m)).unwrap_or_else(|| "system".to_string());
        Choice { theme, mode }
    }

    /// 화면 모드(system/light/dark)만 저장한다.
    pub fn set_mode(&self, mode: &str) -> Result<Choice, String> {
        let mode = mode.trim();
        if !MODES.iter().any(|(id, _)| *id == mode) {
            return Err("알 수 없는 화면 모드입니다.".into());
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("폴더를 만들지 못하였습니다: {e}"))?;
        }
        let tmp = self.path.with_extension("conf.tmp");
        std::fs::write(&tmp, format!("theme={DEFAULT_THEME}\nmode={mode}\n"))
            .and_then(|_| std::fs::rename(&tmp, &self.path))
            .map_err(|e| format!("저장하지 못하였습니다: {e}"))?;
        Ok(Choice { theme: DEFAULT_THEME.to_string(), mode: mode.to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(hex: &str) -> (f64, f64, f64) {
        let h = hex.trim_start_matches('#');
        let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap() as f64 / 255.0;
        (c(0), c(2), c(4))
    }

    fn lum(hex: &str) -> f64 {
        let f = |c: f64| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        let (r, g, b) = rgb(hex);
        0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// 모든 테마의 글자 대비가 WCAG AA (4.5:1) 이상인지
    #[test]
    fn every_theme_meets_aa_contrast() {
        let mut bad = vec![];
        for t in THEMES {
            for (mode, p) in [("light", &t.light), ("dark", &t.dark)] {
                let pairs = [
                    ("text/panel", p.text, p.panel),
                    ("text/bg", p.text, p.bg),
                    ("muted/panel", p.muted, p.panel),
                    ("muted/bg", p.muted, p.bg),
                    ("accent/panel", p.accent, p.panel),
                    ("accent/bg", p.accent, p.bg),
                    ("accent/soft", p.accent, p.accent_soft),
                    ("on_accent/accent", p.on_accent, p.accent),
                    ("nav_text/nav", p.nav_text, p.nav),
                    ("nav_brand/nav", p.nav_brand, p.nav),
                    ("accent2/panel", if mode == "light" { t.accent2.0 } else { t.accent2.1 }, p.panel),
                    ("accent2/bg", if mode == "light" { t.accent2.0 } else { t.accent2.1 }, p.bg),
                ];
                for (name, fg, bg) in pairs {
                    let c = contrast(fg, bg);
                    if c < 4.5 {
                        bad.push(format!("{} {mode} {name} = {c:.2}", t.id));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "대비 부족: {bad:#?}");
    }

    #[test]
    fn css_covers_every_theme_and_mode() {
        let c = css();
        for t in THEMES {
            assert!(c.contains(&format!("[data-theme=\"{}\"] {{", t.id)));
            assert!(c.contains(&format!("[data-theme=\"{}\"][data-mode=\"dark\"]", t.id)));
            assert!(c.contains(&format!("[data-theme=\"{}\"][data-mode=\"system\"]", t.id)));
        }
    }

    #[test]
    fn store_keeps_mode_and_ignores_old_theme() {
        let dir = std::env::temp_dir().join(format!("ewm-theme-{}", std::process::id()));
        let st = ThemeStore::new(&dir);
        assert_eq!(st.get(), Choice { theme: "graphite".into(), mode: "system".into() });
        st.set_mode("dark").unwrap();
        assert_eq!(st.get(), Choice { theme: "graphite".into(), mode: "dark".into() });
        assert!(st.set_mode("sepia").is_err());
        assert_eq!(st.get().mode, "dark");
        // 예전 설정 파일(다른 테마)은 그래파이트로
        std::fs::write(dir.join("theme.conf"), "theme=forest\nmode=light\n").unwrap();
        assert_eq!(st.get(), Choice { theme: "graphite".into(), mode: "light".into() });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
