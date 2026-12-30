//! Sitios de chat con IA que puede abrir el navegador flotante. Solo datos: Islet no guarda claves, no lee lo que se
//! escribe y no tiene cuenta con ninguno.
use crate::problem::https_host;

pub const PRIVACY: &str = "El chat es la página de cada empresa, abierta en el navegador de Islet con tu propia cuenta: todo lo que escribas o subas ahí lo recibe esa empresa. \
Islet no lo lee ni lo guarda; tu inicio de sesión queda en una carpeta de esta PC hasta que la borres.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chat {
    /// Para guardar la elección.
    pub id: &'static str,
    pub name: &'static str,
    pub company: &'static str,
    pub url: &'static str,
    /// Dominios que pueden abrirse dentro, subdominios incluidos: el sitio y sus páginas de inicio de sesión.
    pub domains: &'static [&'static str],
}

const GOOGLE: &str = "accounts.google.com";
/// Al entrar con Google, la página salta un momento por estos sitios suyos para dejar la sesión puesta.
const GOOGLE_STEPS: [&str; 21] = [
    "accounts.youtube.com", "accounts.google.com.mx", "accounts.google.es", "accounts.google.com.ar", "accounts.google.com.co", "accounts.google.cl", "accounts.google.com.pe", "accounts.google.com.ec", "accounts.google.com.gt", "accounts.google.co.cr",
    "accounts.google.com.uy", "accounts.google.com.bo", "accounts.google.com.py", "accounts.google.co.ve", "accounts.google.com.sv", "accounts.google.hn", "accounts.google.com.ni", "accounts.google.com.pa", "accounts.google.com.do", "accounts.google.com.pr", "accounts.google.com.br",
];

pub const CHATS: [Chat; 9] = [
    Chat { id: "chatgpt", name: "ChatGPT", company: "OpenAI", url: "https://chatgpt.com/", domains: &["chatgpt.com", "openai.com", "accounts.google.com", "appleid.apple.com", "login.live.com", "login.microsoftonline.com"] },
    Chat { id: "claude", name: "Claude", company: "Anthropic", url: "https://claude.ai/new", domains: &["claude.ai", "anthropic.com", "claude.com", "accounts.google.com", "appleid.apple.com"] },
    Chat { id: "gemini", name: "Gemini", company: "Google", url: "https://gemini.google.com/app", domains: &["gemini.google.com", "accounts.google.com"] },
    Chat { id: "copilot", name: "Copilot", company: "Microsoft", url: "https://copilot.microsoft.com/", domains: &["copilot.microsoft.com", "login.live.com", "account.live.com", "login.microsoftonline.com", "accounts.google.com", "appleid.apple.com"] },
    Chat { id: "perplexity", name: "Perplexity", company: "Perplexity AI", url: "https://www.perplexity.ai/", domains: &["perplexity.ai", "accounts.google.com", "appleid.apple.com"] },
    Chat { id: "deepseek", name: "DeepSeek", company: "DeepSeek", url: "https://chat.deepseek.com/", domains: &["deepseek.com", "accounts.google.com", "appleid.apple.com"] },
    Chat { id: "grok", name: "Grok", company: "xAI", url: "https://grok.com/", domains: &["grok.com", "x.ai", "x.com", "accounts.google.com", "appleid.apple.com"] },
    Chat { id: "mistral", name: "Mistral", company: "Mistral AI", url: "https://chat.mistral.ai/chat", domains: &["mistral.ai", "accounts.google.com", "appleid.apple.com", "login.live.com", "login.microsoftonline.com"] },
    Chat { id: "qwen", name: "Qwen", company: "Alibaba", url: "https://chat.qwen.ai/", domains: &["qwen.ai", "accounts.google.com", "appleid.apple.com"] },
];

pub fn by_id(id: &str) -> Option<&'static Chat> {
    CHATS.iter().find(|c| c.id == id)
}
impl Chat {
    /// Si esa dirección puede abrirse dentro del chat. Lo demás va al navegador del usuario, y solo si es https.
    pub fn allows(&self, url: &str) -> bool {
        let within = |h: &str, d: &str| h.strip_suffix(d).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
        https_host(url).is_some_and(|h| self.domains.iter().any(|d| within(&h, d)) || self.domains.contains(&GOOGLE) && GOOGLE_STEPS.contains(&&*h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solo_sus_dominios() {
        for c in CHATS {
            assert!(c.allows(c.url), "{}", c.id);
            assert_eq!(by_id(c.id), Some(&c));
            for bad in ["http://chatgpt.com/", "https://evil.com/?https://claude.ai", "https://claude.ai.evil.com/", "https://notclaude.ai/", "https://claude.ai@evil.com/", "file:///C:/x", "javascript:alert(1)", "ms-settings:", "https://drive.google.com/"] {
                assert!(!c.allows(bad), "{} {bad}", c.id);
            }
        }
        assert!(by_id("claude").unwrap().allows("https://accounts.google.com/o/oauth2/v2/auth?x=1"));
        assert!(by_id("gemini").unwrap().allows("https://accounts.google.com.mx/accounts/SetSID") && !by_id("gemini").unwrap().allows("https://accounts.google.evil/"));
        assert_eq!(by_id("otro"), None);
    }
}
