//! Read the compiled palette, not a second copy of its RGB values.
use std::collections::BTreeMap;
use strop_server::config::{Rgb, ThemeId};

pub(super) fn print(name: &str) -> Result<(), String> {
    let theme = ThemeId::from_name(name)
        .ok_or_else(|| format!("unknown theme: {name}"))?
        .palette();
    let mut roles = BTreeMap::new();
    let mut add = |role, Rgb { r, g, b }: Rgb| {
        roles.insert(role, format!("#{r:02x}{g:02x}{b:02x}"));
    };
    macro_rules! group {
        ($group:ident: $($field:ident),+) => {
            $(add(stringify!($field).trim_start_matches("r#"), theme.$group.$field);)+
        };
    }
    add("accent", theme.accent);
    group!(bg: base, surface, raised, cursorline, selection, preview, flash, pair,
        diff_add, diff_del, diff_add_strong, diff_del_strong);
    group!(fg: text, secondary, muted, faint, guide, scrollbar, on_accent);
    group!(mode: insert, visual, replace, pending, terminal);
    group!(diag: error, warning, info, hint);
    group!(diff: add, del, change);
    group!(syn: keyword, function, r#type, string, number, constant, attribute, operator,
        punctuation, comment, variable, property, namespace, heading, link, code);
    serde_json::to_writer(std::io::stdout().lock(), &roles).map_err(|error| error.to_string())
}
