//! Shared validation and physical shortcut mapping.
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(serde::Deserialize)]
pub struct Definition {
    pub id: String,
    pub label: String,
    pub group: String,
    pub contexts: Vec<String>,
    pub defaults: Vec<String>,
}
pub fn definitions() -> &'static Vec<Definition> {
    static CATALOG: OnceLock<Vec<Definition>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../src/core/shortcutCatalog.json"))
            .expect("valid shortcut catalog")
    })
}

pub fn normalize_binding(input: &str) -> Result<String, &'static str> {
    let mut parts: Vec<_> = input.split('+').map(str::trim).collect();
    let key = parts
        .pop()
        .filter(|key| !key.is_empty())
        .ok_or("无法识别这个组合键")?;
    let mut flags = 0;
    let modifiers = [(2, "Ctrl"), (4, "Shift"), (1, "Alt"), (8, "Meta")];
    for part in parts {
        let (flag, _) = modifiers
            .iter()
            .find(|(_, name)| part.eq_ignore_ascii_case(name))
            .ok_or("无法识别这个组合键")?;
        if flags & flag != 0 {
            return Err("组合键重复使用了同一个修饰键");
        }
        flags |= flag;
    }
    let key = if key.len() == 1 {
        key.to_ascii_uppercase()
    } else {
        key.to_owned()
    };
    let normalized = modifiers
        .into_iter()
        .filter(|(flag, _)| flags & flag != 0)
        .map(|(_, text)| text)
        .chain(std::iter::once(key.as_str()))
        .collect::<Vec<_>>()
        .join("+");
    let (_, vk) = native_key(&normalized).ok_or("无法识别这个组合键")?;
    if key.starts_with('F') && key.len() > 1 && key != format!("F{}", vk - 0x6f) {
        return Err("无法识别这个组合键");
    }
    if flags & 8 != 0
        || [
            "Ctrl+Alt+Delete",
            "Alt+Tab",
            "Alt+F4",
            "Ctrl+Escape",
            "Ctrl+Shift+Escape",
            "Alt+Escape",
        ]
        .contains(&normalized.as_str())
    {
        return Err("该组合由操作系统保留");
    }
    if flags & 3 == 0 && (flags != 0 || !(0x70..=0x87).contains(&vk)) {
        return Err("请使用 Ctrl、Alt 组合或功能键，避免覆盖正常输入");
    }
    Ok(normalized)
}
pub fn validate_overrides(overrides: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
    let catalog = definitions();
    for (id, bindings) in overrides {
        if !catalog.iter().any(|definition| &definition.id == id) {
            return Err(format!("未知快捷键命令: {id}"));
        }
        if bindings.len() > 4 {
            return Err(format!("每个命令最多四个组合键: {id}"));
        }
    }
    let mut assigned: BTreeMap<String, Vec<&Definition>> = BTreeMap::new();
    for definition in catalog {
        for binding in overrides
            .get(&definition.id)
            .unwrap_or(&definition.defaults)
        {
            let normalized = normalize_binding(binding)
                .map_err(|error| format!("{}: {error}", definition.label))?;
            let previous = assigned.entry(normalized).or_default();
            for other in previous.iter() {
                if other.id == definition.id {
                    return Err(format!("“{}”重复使用了 {binding}", definition.label));
                }
                let overlaps = definition
                    .contexts
                    .iter()
                    .any(|context| context == "app" || other.contexts.contains(context))
                    || other.contexts.iter().any(|context| context == "app");
                if other.id != definition.id && overlaps {
                    return Err(format!(
                        "{binding} 同时分配给了“{}”与“{}”",
                        other.label, definition.label
                    ));
                }
            }
            previous.push(definition);
        }
    }
    Ok(())
}

const SPECIAL_KEYS: &[(&str, u32)] = &[
    ("Enter", 0x0d),
    ("Space", 0x20),
    ("Tab", 0x09),
    ("Escape", 0x1b),
    ("Backspace", 0x08),
    ("Delete", 0x2e),
    ("Insert", 0x2d),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("ArrowLeft", 0x25),
    ("ArrowUp", 0x26),
    ("ArrowRight", 0x27),
    ("ArrowDown", 0x28),
    ("/", 0xbf),
    (".", 0xbe),
    (",", 0xbc),
    ("-", 0xbd),
    ("=", 0xbb),
    (";", 0xba),
    ("'", 0xde),
    ("[", 0xdb),
    ("]", 0xdd),
    ("\\", 0xdc),
    ("`", 0xc0),
];

pub fn native_key(binding: &str) -> Option<(u32, u32)> {
    let mut parts: Vec<_> = binding.split('+').collect();
    let key = parts.pop()?;
    let mut modifiers = 0;
    for part in parts {
        modifiers |= match part {
            "Ctrl" => 2,
            "Alt" => 1,
            "Shift" => 4,
            "Meta" => 8,
            _ => return None,
        };
    }
    let vk = match key {
        key if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => {
            key.as_bytes()[0].to_ascii_uppercase() as u32
        }
        key if key.starts_with('F') => {
            let function: u32 = key[1..].parse().ok()?;
            if !(1..=24).contains(&function) {
                return None;
            }
            0x6f + function
        }
        _ => SPECIAL_KEYS.iter().find(|(name, _)| *name == key)?.1,
    };
    Some((modifiers, vk))
}

#[cfg(windows)]
pub fn binding_for_native_key(modifiers: u32, vk: u32) -> Option<String> {
    // Bare editing keys are not configurable app shortcuts.
    if modifiers & 3 == 0 && !(0x70..=0x87).contains(&vk) {
        return None;
    }
    let key = match vk {
        0x30..=0x39 | 0x41..=0x5a => char::from(vk as u8).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6f),
        0x6f => "/".to_owned(), // VK_DIVIDE
        _ => SPECIAL_KEYS
            .iter()
            .find(|(_, code)| *code == vk)?
            .0
            .to_owned(),
    };
    let mut binding = String::new();
    if modifiers & 2 != 0 {
        binding.push_str("Ctrl+");
    }
    if modifiers & 4 != 0 {
        binding.push_str("Shift+");
    }
    if modifiers & 1 != 0 {
        binding.push_str("Alt+");
    }
    binding.push_str(&key);
    Some(binding)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_physical_combinations_without_accepting_malformed_keys() {
        assert_eq!(native_key("Ctrl+1"), Some((2, 0x31)));
        assert_eq!(native_key("Ctrl+Shift+/"), Some((6, 0xbf)));
        assert_eq!(native_key("F24"), Some((0, 0x87)));
        assert_eq!(native_key("Ctrl+F25"), None);
        assert_eq!(native_key("Ctrl+something"), None);
    }
    #[test]
    fn settings_validate_defaults_and_overlapping_command_assignments() {
        assert!(validate_overrides(&BTreeMap::new()).is_ok());
        let mut bindings = BTreeMap::from([("markdown.heading1".into(), vec!["Ctrl+F8".into()])]);
        assert!(validate_overrides(&bindings).is_ok());
        bindings.insert("file.save".into(), vec!["Ctrl+F8".into()]);
        assert!(validate_overrides(&bindings).is_err());
        bindings.insert("file.save".into(), vec!["Alt+F4".into()]);
        assert!(validate_overrides(&bindings).is_err());
    }

    #[test]
    fn searches_and_source_can_share_the_same_keys_but_aliases_must_be_unique() {
        let mut bindings = BTreeMap::from([
            ("search.replaceAll".into(), vec!["Ctrl+Enter".into()]),
            ("code.blankLine".into(), vec!["Ctrl+Enter".into()]),
        ]);
        assert!(validate_overrides(&bindings).is_ok());
        bindings.insert("file.save".into(), vec!["Ctrl+Enter".into()]);
        assert!(validate_overrides(&bindings).is_err());
        bindings.insert(
            "file.save".into(),
            vec!["Ctrl+Alt+S".into(), "alt+CTRL+s".into()],
        );
        assert!(validate_overrides(&bindings).unwrap_err().contains("重复"));
    }
}
