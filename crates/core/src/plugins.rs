//! 플러그인 관리: 버전 확인, 켜기·끄기, 등록 중 오류 격리.

use ewm_core_api::{ApiVersion, Plugin, Registry, CORE_API_VERSION};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginState {
    Enabled,
    /// 설정에서 끔.
    Disabled,
    /// 요구하는 코어 API 버전이 맞지 않음.
    Incompatible,
    /// 등록 중 오류.
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct PluginStatus {
    pub id: String,
    pub name: String,
    pub version: String,
    pub requires_api: ApiVersion,
    pub state: PluginState,
}

/// 플러그인을 차례로 등록한다. 한 플러그인이 실패해도 나머지는 계속 켜진다.
/// 실패한 플러그인이 등록 도중 넣은 항목은 버린다.
pub fn load_plugins(plugins: &[Box<dyn Plugin>], disabled: &[String], reg: &mut Registry) -> Vec<PluginStatus> {
    let mut out = Vec::new();
    for p in plugins {
        let m = p.manifest();
        let state = if disabled.contains(&m.id) {
            PluginState::Disabled
        } else if !CORE_API_VERSION.satisfies(m.requires_api) {
            tracing::warn!(
                "플러그인 '{}' 은 코어 API {} 이 필요하지만 현재 {} — 켜지 않습니다.",
                m.id,
                m.requires_api,
                CORE_API_VERSION
            );
            PluginState::Incompatible
        } else {
            let mut tmp = Registry::default();
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.register(&mut tmp))) {
                Ok(()) => {
                    merge(reg, tmp);
                    PluginState::Enabled
                }
                Err(e) => {
                    let msg = e
                        .downcast_ref::<&str>()
                        .map(|s| s.to_string())
                        .or_else(|| e.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "알 수 없는 오류".into());
                    tracing::error!("플러그인 '{}' 등록 실패: {msg}", m.id);
                    PluginState::Failed(msg)
                }
            }
        };
        out.push(PluginStatus { id: m.id, name: m.name, version: m.version, requires_api: m.requires_api, state });
    }
    reg.menus.sort_by_key(|m| m.order);
    reg.dashboard_cards.sort_by_key(|(o, _)| *o);
    out
}

fn merge(dst: &mut Registry, src: Registry) {
    dst.menus.extend(src.menus);
    dst.dashboard_cards.extend(src.dashboard_cards);
    dst.pages.extend(src.pages);
    dst.kinds.extend(src.kinds);
    dst.adapter_factories.extend(src.adapter_factories);
    dst.actions.extend(src.actions);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ewm_core_api::{Manifest, MenuItem};

    struct P(&'static str, ApiVersion, bool);
    impl Plugin for P {
        fn manifest(&self) -> Manifest {
            Manifest { id: self.0.into(), name: self.0.into(), version: "0.1.0".into(), requires_api: self.1 }
        }
        fn register(&self, reg: &mut Registry) {
            reg.add_menu(MenuItem { title: self.0.into(), path: format!("/p/{}", self.0), order: 1, mobile_tab: false });
            if self.2 {
                panic!("boom");
            }
        }
    }

    #[test]
    fn statuses() {
        let v1 = ApiVersion { major: 1, minor: 0 };
        let plugins: Vec<Box<dyn Plugin>> = vec![
            Box::new(P("ok", v1, false)),
            Box::new(P("off", v1, false)),
            Box::new(P("future", ApiVersion { major: 9, minor: 0 }, false)),
            Box::new(P("crash", v1, true)),
        ];
        let mut reg = Registry::default();
        let st = load_plugins(&plugins, &["off".into()], &mut reg);
        assert_eq!(st[0].state, PluginState::Enabled);
        assert_eq!(st[1].state, PluginState::Disabled);
        assert_eq!(st[2].state, PluginState::Incompatible);
        assert_eq!(st[3].state, PluginState::Failed("boom".into()));
        assert_eq!(reg.menus.len(), 1);
        assert_eq!(reg.menus[0].title, "ok");
    }
}
