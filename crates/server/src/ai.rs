//! AI 정리: 기술 문서 본문의 문장·구성을 다듬는다 (작성·고치기 화면의 'AI 정리 요청').
//!
//! - 제공자는 `TextPolisher` 를 구현해 바꿀 수 있다. 지금은 OpenAI(ChatGPT) Responses API.
//!   나중에 로컬 모델(예: Ollama)을 붙이려면 같은 trait 을 구현하면 된다.
//! - API 키는 비밀: 설정 화면에서 넣고 `data_dir/secrets/openai.key` (권한 600)에만 둔다.
//!   화면에는 가려서 보이고, 로그·오류 문구에도 키를 남기지 않는다.
//! - 모델 이름은 설정에서 바꿀 수 있다 (`data_dir/ai.conf` 의 `model = ...`).
//! - 문서 내용은 버튼을 눌렀을 때만 OpenAI로 보낸다.

use std::path::PathBuf;
use std::time::Duration;

use ewm_core_api::TextPolisher;

pub const DEFAULT_MODEL: &str = "gpt-6.3-astra";
const API: &str = "https://api.openai.com/v1";
const TIMEOUT_SECS: u64 = 120;

/// AI에게 주는 규칙.
pub const INSTRUCTIONS: &str = "당신은 시스템 엔지니어 기술 문서의 문장을 다듬는 편집자입니다. \
입력은 Markdown 형식의 기술 문서 본문이며, 아래 규칙을 반드시 지켜 다듬은 본문만 출력합니다.

1. 문장은 공적이고 정중한 한국어 문어체로 다듬습니다. 서술문은 '~합니다' 체로 통일하고, 목록의 짧은 항목은 명사형 종결(예: '백업 완료 여부 확인')을 사용할 수 있습니다. 구어체, 줄임말, 비속어는 쓰지 않습니다.
2. 원문에 없는 사실, 수치, 절차, 원인, 권고를 추가하거나 추측하지 않습니다. 내용을 빼지도 않습니다. 의미가 불분명한 부분은 그대로 둡니다.
3. 다음은 한 글자도 바꾸지 않습니다: 코드 블록(``` 로 감싼 부분) 전체, `인라인 코드`, 명령어, 파일 경로, IP 주소, 호스트명, 시리얼 번호, 버전, 모델명, 고객사명, 숫자와 단위, URL, [[문서 링크]].
4. 문서 구조를 유지합니다: '#' 및 '##' 제목 줄은 글자 그대로 두고, 섹션 순서와 개수를 바꾸지 않습니다. 내용이 비어 있는 섹션은 비워 둡니다. 표는 표 형태와 열 구성을 유지합니다. 번호 목록의 번호와 순서를 유지합니다.
5. 출력은 다듬은 Markdown 본문만 작성합니다. 설명, 인사말, 변경 요약을 덧붙이지 않고, 결과 전체를 코드 블록으로 감싸지 않습니다.";

/// OpenAI Responses API 로 다듬기.
pub struct OpenAi {
    key: String,
    model: String,
}

impl OpenAi {
    pub fn new(key: String, model: String) -> Self {
        Self { key, model }
    }

    fn agent() -> ureq::Agent {
        ureq::AgentBuilder::new().timeout(Duration::from_secs(TIMEOUT_SECS)).build()
    }

    /// 키가 맞는지, 설정한 모델을 쓸 수 있는지 확인한다.
    pub fn test(&self) -> Result<String, String> {
        let r = Self::agent().get(&format!("{API}/models")).set("Authorization", &format!("Bearer {}", self.key)).call();
        let text = match r {
            Ok(resp) => resp.into_string().map_err(|e| format!("응답을 읽지 못하였습니다 ({})", e.kind()))?,
            Err(e) => return Err(http_error(e)),
        };
        let ids = model_ids(&text)?;
        if ids.iter().any(|m| *m == self.model) {
            return Ok(format!("연결되었습니다. 모델 '{}'을(를) 사용할 수 있습니다.", self.model));
        }
        let mut gpt: Vec<&String> = ids.iter().filter(|m| m.starts_with("gpt-")).collect();
        gpt.sort();
        gpt.reverse();
        let sample = gpt.iter().take(8).map(|s| s.as_str()).collect::<Vec<_>>().join(", ");
        Err(format!("키는 유효하나 모델 '{}'을(를) 찾을 수 없습니다. 사용 가능한 모델(예시): {sample}", self.model))
    }
}

impl TextPolisher for OpenAi {
    fn polish(&self, markdown: &str) -> Result<String, String> {
        let body = serde_json::json!({
            "model": self.model,
            "instructions": INSTRUCTIONS,
            "input": markdown,
            "reasoning": { "effort": "medium" },
            "max_output_tokens": 16000,
        });
        let r = Self::agent()
            .post(&format!("{API}/responses"))
            .set("Authorization", &format!("Bearer {}", self.key))
            .set("Content-Type", "application/json")
            .send_string(&body.to_string());
        match r {
            Ok(resp) => {
                let text = resp.into_string().map_err(|e| format!("응답을 읽지 못하였습니다 ({})", e.kind()))?;
                parse_response(&text)
            }
            Err(e) => Err(http_error(e)),
        }
    }
}

/// Responses API 응답에서 정리된 글을 꺼낸다.
pub fn parse_response(text: &str) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|_| "AI 응답 형식을 읽지 못하였습니다.".to_string())?;
    let mut out = String::new();
    let mut refused = false;
    for item in v["output"].as_array().into_iter().flatten() {
        if item["type"] != "message" {
            continue;
        }
        for c in item["content"].as_array().into_iter().flatten() {
            match c["type"].as_str() {
                Some("output_text") => out.push_str(c["text"].as_str().unwrap_or("")),
                Some("refusal") => refused = true,
                _ => {}
            }
        }
    }
    if refused && out.trim().is_empty() {
        return Err("AI가 정리를 거절하였습니다. 원문으로 저장하시거나 내용을 수정한 후 다시 요청하십시오.".into());
    }
    if v["status"] == "incomplete" {
        let why = v["incomplete_details"]["reason"].as_str().unwrap_or("");
        return Err(if why == "max_output_tokens" {
            "문서가 길어 AI 응답이 중간에 잘렸습니다. 문서를 나누어 요청하십시오.".into()
        } else {
            format!("AI 응답이 완료되지 않았습니다 ({why}).")
        });
    }
    if out.trim().is_empty() {
        return Err("AI가 빈 결과를 돌려주었습니다.".into());
    }
    Ok(out)
}

fn model_ids(text: &str) -> Result<Vec<String>, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|_| "모델 목록을 읽지 못하였습니다.".to_string())?;
    Ok(v["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(str::to_string)).collect())
}

/// HTTP 오류를 화면용 문구로. 주소·키는 넣지 않는다.
fn http_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, resp) => {
            let msg = resp
                .into_string()
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
                .unwrap_or_default();
            let hint = match code {
                401 => " API 키를 확인하십시오.",
                429 => " 사용량 한도 또는 결제 상태를 확인하십시오.",
                _ => "",
            };
            format!("OpenAI 오류 {code}: {}{hint}", redact(&msg))
        }
        ureq::Error::Transport(t) => format!("OpenAI에 연결하지 못하였습니다 ({:?}).", t.kind()),
    }
}

/// 문구 안의 키 모양(sk-…)을 가린다.
pub fn redact(s: &str) -> String {
    s.split(' ')
        .map(|w| if w.trim_start_matches(['"', '\'', '(']).starts_with("sk-") { "sk-…" } else { w })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 화면에 보일 가린 키.
pub fn mask(key: &str) -> String {
    let n = key.chars().count();
    if n <= 10 {
        return "…".into();
    }
    let head: String = key.chars().take(3).collect();
    let tail: String = key.chars().skip(n - 4).collect();
    format!("{head}…{tail}")
}

/// 설정 화면의 'AI 정리': 키와 모델을 보관한다.
pub struct AiSettings {
    secret: PathBuf,
    conf: PathBuf,
}

impl AiSettings {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self { secret: data_dir.join("secrets").join("openai.key"), conf: data_dir.join("ai.conf") }
    }

    pub fn key(&self) -> Option<String> {
        std::fs::read_to_string(&self.secret).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    pub fn model(&self) -> String {
        std::fs::read_to_string(&self.conf)
            .ok()
            .and_then(|t| {
                t.lines().find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == "model").map(|(_, v)| v.trim().to_string()))
            })
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| DEFAULT_MODEL.to_string())
    }

    pub fn set_model(&self, model: &str) -> Result<(), String> {
        let m = model.trim();
        if m.is_empty() || m.len() > 80 || !m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':')) {
            return Err("모델 이름은 영문, 숫자, - . _ : 만 사용할 수 있습니다.".into());
        }
        std::fs::write(&self.conf, format!("model = {m}\n")).map_err(|e| e.to_string())
    }

    pub fn set_key(&self, key: Option<&str>) -> Result<(), String> {
        match key.map(str::trim).filter(|k| !k.is_empty()) {
            None => {
                let _ = std::fs::remove_file(&self.secret);
                Ok(())
            }
            Some(k) => {
                if !k.starts_with("sk-") || k.len() < 20 || k.chars().any(char::is_whitespace) {
                    return Err("OpenAI API 키 형식이 아닙니다 (sk- 로 시작합니다).".into());
                }
                let dir = self.secret.parent().ok_or("폴더 없음")?;
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                let tmp = dir.join(".openai.key.tmp");
                std::fs::write(&tmp, k).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
                    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
                }
                std::fs::rename(&tmp, &self.secret).map_err(|e| e.to_string())
            }
        }
    }

    /// 키가 있으면 다듬기 제공자.
    pub fn polisher(&self) -> Option<OpenAi> {
        self.key().map(|k| OpenAi::new(k, self.model()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_responses_output() {
        let ok = r###"{"status":"completed","output":[{"type":"reasoning","summary":[]},
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":"## 1. 개요\n\n정리된 문장입니다."}]}]}"###;
        assert_eq!(parse_response(ok).unwrap(), "## 1. 개요\n\n정리된 문장입니다.");
        let refused = r#"{"status":"completed","output":[{"type":"message","content":[{"type":"refusal","refusal":"no"}]}]}"#;
        assert!(parse_response(refused).unwrap_err().contains("거절"));
        let cut = r#"{"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"output":[]}"#;
        assert!(parse_response(cut).unwrap_err().contains("잘렸습니다"));
        assert!(parse_response("nope").is_err());
        assert_eq!(model_ids(r#"{"data":[{"id":"gpt-a"},{"id":"gpt-b"}]}"#).unwrap(), vec!["gpt-a", "gpt-b"]);
    }

    #[test]
    fn key_is_secret_and_masked() {
        let dir = tempfile::tempdir().unwrap();
        let s = AiSettings::new(dir.path());
        assert!(s.key().is_none() && s.polisher().is_none());
        assert_eq!(s.model(), DEFAULT_MODEL);
        assert!(s.set_key(Some("not-a-key")).is_err());
        s.set_key(Some(" sk-proj-abcdefghijklmnop1234 ")).unwrap();
        assert_eq!(s.key().as_deref(), Some("sk-proj-abcdefghijklmnop1234"));
        assert_eq!(mask("sk-proj-abcdefghijklmnop1234"), "sk-…1234");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("secrets/openai.key")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        s.set_model("gpt-5.1").unwrap();
        assert_eq!(s.model(), "gpt-5.1");
        assert!(s.set_model("bad model; rm").is_err());
        s.set_key(None).unwrap();
        assert!(s.key().is_none());
        assert_eq!(redact("Incorrect API key provided: sk-proj-abc***xyz. See"), "Incorrect API key provided: sk-… See");
    }
}
