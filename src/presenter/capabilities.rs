use super::Backend;
use crate::PixelSize;
use std::collections::BTreeMap;

/// Strength of evidence for one graphics protocol.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProtocolSupport {
    /// No evidence; do not automatically select it.
    #[default]
    Unknown,
    /// Environment metadata advertises a known implementation.
    Advertised,
    /// A terminal reply explicitly confirmed the protocol.
    Confirmed,
}

/// Side-effect-free query bytes and response parser helpers.
///
/// The library never reads stdin on its own: stealing bytes from the TUI event
/// loop is worse than a conservative fallback. Send these queries before the
/// event loop and feed the collected response to [`TerminalCapabilities::confirm_from_reply`].
pub struct TerminalProbe;

impl TerminalProbe {
    /// Kitty transmit/query followed by DA1, which guarantees a response from
    /// ordinary terminals too.
    #[must_use]
    pub fn query_bytes() -> &'static [u8] {
        b"\x1b_Gi=31777,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[c\x1b[16t"
    }
}

/// Conservative terminal capability report.
#[derive(Clone, Debug)]
pub struct TerminalCapabilities {
    /// Kitty graphics evidence.
    pub kitty: ProtocolSupport,
    /// iTerm inline-image evidence.
    pub iterm2: ProtocolSupport,
    /// Sixel evidence.
    pub sixel: ProtocolSupport,
    /// 24-bit SGR color evidence.
    pub truecolor: bool,
    /// Running inside tmux.
    pub tmux: bool,
    /// Human terminal program label if advertised.
    pub terminal_program: Option<String>,
    /// Physical size of one terminal cell, confirmed by an XTWINOPS reply.
    pub cell_pixels: Option<PixelSize>,
}

impl TerminalCapabilities {
    /// Detects without writing control sequences or reading input.
    #[must_use]
    pub fn detect() -> Self {
        Self::from_env(&std::env::vars().collect())
    }

    /// Deterministic detector used by tests and embedding applications.
    #[must_use]
    pub fn from_env(env: &BTreeMap<String, String>) -> Self {
        let get = |key: &str| env.get(key).map_or("", String::as_str);
        let term = get("TERM").to_ascii_lowercase();
        let program = get("TERM_PROGRAM");
        let kitty = if !get("KITTY_WINDOW_ID").is_empty()
            || !get("WEZTERM_PANE").is_empty()
            || term.contains("kitty")
            || term.contains("ghostty")
            || matches!(program, "WezTerm" | "ghostty")
        {
            ProtocolSupport::Advertised
        } else {
            ProtocolSupport::Unknown
        };
        let iterm2 = if program == "iTerm.app" || !get("ITERM_SESSION_ID").is_empty() {
            ProtocolSupport::Advertised
        } else {
            ProtocolSupport::Unknown
        };
        let sixel = if term.contains("sixel")
            || term.contains("mlterm")
            || term.contains("yaft")
            || get("TERM_FEATURES").to_ascii_lowercase().contains("sixel")
        {
            ProtocolSupport::Advertised
        } else {
            ProtocolSupport::Unknown
        };
        let truecolor = matches!(
            get("COLORTERM").to_ascii_lowercase().as_str(),
            "truecolor" | "24bit"
        ) || term.contains("direct")
            || kitty != ProtocolSupport::Unknown
            || iterm2 != ProtocolSupport::Unknown;
        Self {
            kitty,
            iterm2,
            sixel,
            truecolor,
            tmux: !get("TMUX").is_empty(),
            terminal_program: (!program.is_empty()).then(|| program.to_owned()),
            cell_pixels: None,
        }
    }

    /// Upgrades protocol evidence from terminal response bytes. Kitty replies
    /// contain `_Gi=31777;OK`; DA1 parameter 4 traditionally advertises Sixel.
    pub fn confirm_from_reply(&mut self, reply: &[u8]) {
        if contains(reply, b"_Gi=31777") && contains(reply, b";OK") {
            self.kitty = ProtocolSupport::Confirmed;
        }
        if da1_has_parameter(reply, 4) {
            self.sixel = ProtocolSupport::Confirmed;
        }
        self.cell_pixels = parse_cell_pixels(reply).or(self.cell_pixels);
    }

    /// Best backend in quality/compatibility order.
    #[must_use]
    pub fn recommended(&self) -> Backend {
        if self.kitty != ProtocolSupport::Unknown {
            Backend::Kitty
        } else if self.iterm2 != ProtocolSupport::Unknown {
            Backend::Iterm2
        } else if self.sixel != ProtocolSupport::Unknown {
            Backend::Sixel
        } else {
            Backend::Quadrant
        }
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn da1_has_parameter(reply: &[u8], parameter: u32) -> bool {
    let text = String::from_utf8_lossy(reply);
    text.split("\x1b[?").skip(1).any(|tail| {
        tail.split('c')
            .next()
            .unwrap_or_default()
            .split(';')
            .any(|value| value.parse::<u32>() == Ok(parameter))
    })
}

fn parse_cell_pixels(reply: &[u8]) -> Option<PixelSize> {
    let text = String::from_utf8_lossy(reply);
    text.split("\x1b[6;").skip(1).find_map(|tail| {
        let body = tail.split('t').next()?;
        let mut fields = body.split(';');
        let height = fields.next()?.parse().ok()?;
        let width = fields.next()?.parse().ok()?;
        PixelSize::new(width, height).ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_kitty_and_tmux() {
        let env = BTreeMap::from([
            ("TERM".into(), "xterm-kitty".into()),
            ("TMUX".into(), "/tmp/tmux".into()),
        ]);
        let capabilities = TerminalCapabilities::from_env(&env);
        assert_eq!(capabilities.recommended(), Backend::Kitty);
        assert!(capabilities.tmux);
    }

    #[test]
    fn reply_confirms_kitty_and_sixel() {
        let mut capabilities = TerminalCapabilities::from_env(&BTreeMap::new());
        capabilities.confirm_from_reply(b"\x1b_Gi=31777;OK\x1b\\\x1b[?1;2;4c\x1b[6;18;9t");
        assert_eq!(capabilities.kitty, ProtocolSupport::Confirmed);
        assert_eq!(capabilities.sixel, ProtocolSupport::Confirmed);
        assert_eq!(capabilities.cell_pixels, PixelSize::new(9, 18).ok());
    }
}
