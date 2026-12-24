//! Accessibility / UI Automation element selector matching, snapshot ref caching, Playwright-style formatting,
//! and coordinate-to-AX discovery hints for `deskmelt-mcp`.

use std::collections::HashMap;
use std::fmt::Write as _;

use dm_protocol::{ElementAction, ElementSnapshot, Size, UIElement};
use serde::{Deserialize, Serialize};

/// Selector identifying a UI element semantically without relying on pixel coordinates.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ElementSelector {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
}

impl ElementSelector {
    pub fn is_empty(&self) -> bool {
        self.role.as_deref().is_none_or(|s| s.trim().is_empty())
            && self.name.as_deref().is_none_or(|s| s.trim().is_empty())
            && self.identifier.as_deref().is_none_or(|s| s.trim().is_empty())
    }
}

/// Element wait condition for `wait`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementWaitSpec {
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub identifier: Option<String>,
    #[serde(default)]
    pub gone: bool,
}

impl ElementWaitSpec {
    pub fn selector(&self) -> ElementSelector {
        ElementSelector {
            role: self.role.clone(),
            name: self.name.clone(),
            identifier: self.identifier.clone(),
        }
    }
}

/// Cached element tree snapshot for a window stream, indexed by `ref` (`e0`, `e1`, ...).
#[derive(Clone, Debug)]
pub struct CachedSnapshot {
    pub generation: u64,
    pub window_size: Size,
    pub nodes: Vec<UIElement>,
    pub by_ref: HashMap<String, usize>,
}

impl CachedSnapshot {
    pub fn from_snapshot(snapshot: ElementSnapshot, window_size: Size) -> Self {
        let mut by_ref = HashMap::with_capacity(snapshot.nodes.len());
        for (idx, node) in snapshot.nodes.iter().enumerate() {
            by_ref.insert(format!("e{}", node.id), idx);
        }
        Self {
            generation: snapshot.generation,
            window_size,
            nodes: snapshot.nodes,
            by_ref,
        }
    }

    pub fn get_ref(&self, ref_id: &str) -> Option<&UIElement> {
        let normalized = if ref_id.starts_with('e') {
            ref_id.to_string()
        } else {
            format!("e{ref_id}")
        };
        self.by_ref.get(&normalized).and_then(|&idx| self.nodes.get(idx))
    }
}

/// Accessibility identification returned when inspecting coordinates (e.g. during pixel `click`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HitElementInfo {
    pub role: String,
    pub platform_role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub actions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector: Option<ElementSelector>,
    pub hint: String,
}

pub fn action_name(action: &ElementAction) -> &'static str {
    match action {
        ElementAction::Press {} => "press",
        ElementAction::Focus {} => "focus",
        ElementAction::SetValue { .. } => "setValue",
        ElementAction::Toggle {} => "toggle",
        ElementAction::Expand {} => "expand",
        ElementAction::Collapse {} => "collapse",
        ElementAction::Select {} => "select",
        ElementAction::ShowMenu {} => "showMenu",
        ElementAction::Increment {} => "increment",
        ElementAction::Decrement {} => "decrement",
        ElementAction::ScrollIntoView {} => "scrollIntoView",
    }
}

pub fn parse_action(action: &str, value: Option<String>) -> Result<ElementAction, String> {
    match action.trim() {
        "press" => Ok(ElementAction::Press {}),
        "focus" => Ok(ElementAction::Focus {}),
        "setValue" | "set_value" => {
            let text = value.ok_or_else(|| "action \"setValue\" requires a `value` string".to_string())?;
            Ok(ElementAction::SetValue { value: text })
        }
        "toggle" => Ok(ElementAction::Toggle {}),
        "expand" => Ok(ElementAction::Expand {}),
        "collapse" => Ok(ElementAction::Collapse {}),
        "select" => Ok(ElementAction::Select {}),
        "showMenu" | "show_menu" => Ok(ElementAction::ShowMenu {}),
        "increment" => Ok(ElementAction::Increment {}),
        "decrement" => Ok(ElementAction::Decrement {}),
        "scrollIntoView" | "scroll_into_view" => Ok(ElementAction::ScrollIntoView {}),
        other => Err(format!("unsupported element action: {other}")),
    }
}

pub fn hit_element_from_node(node: &UIElement, window_id: u32) -> Option<HitElementInfo> {
    let has_identity = node.name.is_some() || node.identifier.is_some();
    let is_generic = matches!(node.role.as_str(), "window" | "group" | "scrollArea" | "unknown");
    if !has_identity && is_generic && node.actions.is_empty() && node.value.is_none() {
        return None;
    }

    let actions: Vec<String> = node.actions.iter().map(|a| action_name(a).to_string()).collect();
    let selector = has_identity.then(|| ElementSelector {
        role: Some(node.role.clone()),
        name: node.name.clone(),
        identifier: node.identifier.clone(),
    });
    let hint = if has_identity {
        let mut details = vec![format!("role='{}'", node.role)];
        if let Some(name) = &node.name {
            details.push(format!("name='{}'", escape_inline(name)));
        }
        if let Some(identifier) = &node.identifier {
            details.push(format!("identifier='{}'", escape_inline(identifier)));
        }
        format!(
            "Accessibility element identified ({}). For subsequent interactions on this element, prefer calling `element_action` or `click` with `selector` (or `snapshot` `ref`) instead of coordinates or screenshots.",
            details.join(", ")
        )
    } else {
        format!(
            "Accessibility element at this position has role='{}' without name or identifier. Call `snapshot` on windowID {} to inspect the UI tree and obtain a `ref`.",
            node.role, window_id
        )
    };

    Some(HitElementInfo {
        role: node.role.clone(),
        platform_role: node.platform_role.clone(),
        name: node.name.clone(),
        identifier: node.identifier.clone(),
        value: node.value.clone(),
        actions,
        selector,
        hint,
    })
}

pub fn select_best_node<'a>(nodes: &'a [UIElement], selector: &ElementSelector) -> Result<&'a UIElement, String> {
    if selector.is_empty() {
        return Err("selector must specify at least one of `role`, `name`, or `identifier`".into());
    }
    let role_q = selector.role.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let name_q = selector.name.as_deref().filter(|s| !s.is_empty());
    let id_q = selector.identifier.as_deref().map(str::trim).filter(|s| !s.is_empty());

    let mut best: Option<(u8, &'a UIElement)> = None;
    for node in nodes {
        if let Some(role) = role_q
            && !node.role.eq_ignore_ascii_case(role)
        {
            continue;
        }
        let mut score: u8 = 0;
        if let Some(id) = id_q {
            match node.identifier.as_deref() {
                Some(v) if v == id => score += 4,
                Some(v) if v.eq_ignore_ascii_case(id) => score += 2,
                _ => continue,
            }
        }
        if let Some(name) = name_q {
            match node.name.as_deref() {
                Some(v) if v == name => score += 4,
                Some(v) if v.eq_ignore_ascii_case(name) => score += 2,
                _ => continue,
            }
        }
        if node.is_enabled {
            score += 2;
        }
        if !node.actions.is_empty() {
            score += 1;
        }
        if best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, node));
        }
    }

    best.map(|(_, node)| node)
        .ok_or_else(|| format!("no UI element matched selector {selector:?}"))
}

/// What `snapshot`'s `filter` keeps: the nodes that match every given field, and the path of ancestors to each.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NodeFilter {
    /// The element's role, compared case-insensitively and exactly (`button`, `textField`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// A regular expression searched in the element's name, description or value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_regex: Option<String>,
    /// The element's identifier, compared case-insensitively and exactly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
}

impl NodeFilter {
    pub fn is_empty(&self) -> bool {
        self.role.as_deref().is_none_or(|s| s.trim().is_empty())
            && self.name_regex.as_deref().is_none_or(|s| s.trim().is_empty())
            && self.identifier.as_deref().is_none_or(|s| s.trim().is_empty())
    }
}

/// Narrows `nodes` to those matching `filter` plus their ancestors (so the tree text keeps its shape), in the original
/// order. Returns the kept nodes and how many of them matched.
pub fn filter_nodes(nodes: &[UIElement], filter: &NodeFilter) -> Result<(Vec<UIElement>, usize), String> {
    let name_re = match filter.name_regex.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(pattern) => Some(crate::regex::Regex::new(pattern).map_err(|e| format!("invalid filter.nameRegex: {e}"))?),
        None => None,
    };
    let role = filter.role.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let identifier = filter.identifier.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let matches = |n: &UIElement| {
        role.is_none_or(|r| n.role.eq_ignore_ascii_case(r))
            && identifier.is_none_or(|i| n.identifier.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(i)))
            && name_re.as_ref().is_none_or(|re| {
                [n.name.as_deref(), n.description.as_deref(), n.value.as_deref()]
                    .into_iter()
                    .flatten()
                    .any(|text| re.is_match(text))
            })
    };
    let by_id: HashMap<u32, &UIElement> = nodes.iter().map(|n| (n.id, n)).collect();
    let mut keep: std::collections::HashSet<u32> = std::collections::HashSet::new();
    let mut matched = 0usize;
    for node in nodes.iter().filter(|n| matches(n)) {
        matched += 1;
        let mut current = Some(node);
        while let Some(n) = current {
            if !keep.insert(n.id) {
                break;
            }
            current = n.parent.and_then(|p| by_id.get(&p).copied());
        }
    }
    Ok((nodes.iter().filter(|n| keep.contains(&n.id)).cloned().collect(), matched))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotNodeView<'a> {
    #[serde(rename = "ref")]
    pub ref_id: String,
    #[serde(flatten)]
    pub element: &'a UIElement,
}

pub fn node_views(nodes: &[UIElement]) -> Vec<SnapshotNodeView<'_>> {
    nodes
        .iter()
        .map(|el| SnapshotNodeView {
            ref_id: format!("e{}", el.id),
            element: el,
        })
        .collect()
}

/// Formats an element tree snapshot as compact Playwright-style indented lines with `[ref=eN]`.
pub fn format_tree_text(nodes: &[UIElement]) -> String {
    if nodes.is_empty() {
        return String::from("(empty)");
    }
    let mut id_to_idx: HashMap<u32, usize> = HashMap::with_capacity(nodes.len());
    for (idx, n) in nodes.iter().enumerate() {
        id_to_idx.insert(n.id, idx);
    }
    let mut children: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    for (idx, n) in nodes.iter().enumerate() {
        let parent_idx = n.parent.and_then(|pid| id_to_idx.get(&pid).copied());
        children.entry(parent_idx).or_default().push(idx);
    }

    let mut out = String::new();
    let roots = children.get(&None).cloned().unwrap_or_default();
    for root_idx in roots {
        write_node(&mut out, nodes, &children, root_idx, 0);
    }
    out
}

fn write_node(
    out: &mut String,
    nodes: &[UIElement],
    children: &HashMap<Option<usize>, Vec<usize>>,
    idx: usize,
    depth: usize,
) {
    let n = &nodes[idx];
    for _ in 0..depth {
        out.push_str("  ");
    }
    let _ = write!(out, "- {}", n.role);
    if let Some(name) = &n.name {
        let _ = write!(out, " \"{}\"", escape_inline(name));
    }
    let _ = write!(out, " [ref=e{}]", n.id);
    if let Some(id) = &n.identifier {
        let _ = write!(out, " (id=\"{}\")", escape_inline(id));
    }
    if let Some(val) = &n.value {
        let _ = write!(out, " value=\"{}\"", escape_inline(val));
    }
    if !n.is_enabled {
        out.push_str(" [disabled]");
    }
    if n.is_focused == Some(true) {
        out.push_str(" [focused]");
    }
    if n.is_selected == Some(true) {
        out.push_str(" [selected]");
    }
    if let Some(checked) = n.is_checked {
        out.push_str(if checked { " [checked]" } else { " [unchecked]" });
    }
    if let Some(expanded) = n.is_expanded {
        out.push_str(if expanded { " [expanded]" } else { " [collapsed]" });
    }
    if !n.actions.is_empty() {
        let acts: Vec<&str> = n.actions.iter().map(action_name).collect();
        let _ = write!(out, " [actions: {}]", acts.join(","));
    }
    out.push('\n');

    if let Some(kids) = children.get(&Some(idx)) {
        for &kid in kids {
            write_node(out, nodes, children, kid, depth + 1);
        }
    }
}

fn escape_inline(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_protocol::Rect;

    fn sample_nodes() -> Vec<UIElement> {
        vec![
            UIElement {
                id: 0,
                parent: None,
                role: "window".into(),
                platform_role: "AXWindow".into(),
                name: Some("Notes".into()),
                value: None,
                identifier: None,
                description: None,
                frame: Rect::new(0.0, 0.0, 800.0, 600.0),
                is_enabled: true,
                is_focused: Some(true),
                is_selected: None,
                is_checked: None,
                is_expanded: None,
                actions: vec![ElementAction::Focus {}],
            },
            UIElement {
                id: 1,
                parent: Some(0),
                role: "button".into(),
                platform_role: "AXButton".into(),
                name: Some("Save".into()),
                value: None,
                identifier: Some("save-btn".into()),
                description: Some("Save note".into()),
                frame: Rect::new(700.0, 12.0, 80.0, 28.0),
                is_enabled: true,
                is_focused: None,
                is_selected: None,
                is_checked: None,
                is_expanded: None,
                actions: vec![ElementAction::Press {}],
            },
            UIElement {
                id: 2,
                parent: Some(0),
                role: "textField".into(),
                platform_role: "AXSecureTextField".into(),
                name: Some("Password".into()),
                value: None,
                identifier: Some("pw-field".into()),
                description: None,
                frame: Rect::new(20.0, 60.0, 200.0, 24.0),
                is_enabled: true,
                is_focused: Some(false),
                is_selected: None,
                is_checked: None,
                is_expanded: None,
                actions: vec![ElementAction::SetValue { value: String::new() }],
            },
        ]
    }

    #[test]
    fn formats_playwright_style_tree_and_resolves_selectors() {
        let nodes = sample_nodes();
        let text = format_tree_text(&nodes);
        assert!(text.contains("- window \"Notes\" [ref=e0] [focused] [actions: focus]\n"));
        assert!(text.contains("  - button \"Save\" [ref=e1] (id=\"save-btn\") [actions: press]\n"));
        assert!(text.contains("  - textField \"Password\" [ref=e2] (id=\"pw-field\") [actions: setValue]\n"));

        let sel = ElementSelector {
            role: Some("button".into()),
            name: Some("Save".into()),
            identifier: None,
        };
        let found = select_best_node(&nodes, &sel).expect("match button");
        assert_eq!(found.id, 1);
    }

    fn filter(role: Option<&str>, name_regex: Option<&str>, identifier: Option<&str>) -> NodeFilter {
        NodeFilter {
            role: role.map(str::to_string),
            name_regex: name_regex.map(str::to_string),
            identifier: identifier.map(str::to_string),
        }
    }

    #[test]
    fn filter_keeps_matches_and_their_ancestors_only() {
        let nodes = sample_nodes();
        // A button: the window above it stays so that the tree keeps its shape; the other child goes.
        let (kept, matched) = filter_nodes(&nodes, &filter(Some("Button"), None, None)).unwrap();
        assert_eq!((matched, kept.iter().map(|n| n.id).collect::<Vec<_>>()), (1, vec![0, 1]));
        // The name regex also looks at the description and is case-sensitive like the crate's `Regex`.
        let (kept, _) = filter_nodes(&nodes, &filter(None, Some("Save note"), None)).unwrap();
        assert_eq!(kept.iter().map(|n| n.id).collect::<Vec<_>>(), vec![0, 1]);
        // Fields combine with AND: a button called Password does not exist.
        let (kept, matched) = filter_nodes(&nodes, &filter(Some("button"), Some("Password"), None)).unwrap();
        assert!(kept.is_empty() && matched == 0);
        // Identifier, exact and case-insensitive; the tree text of the kept nodes has the original refs.
        let (kept, _) = filter_nodes(&nodes, &filter(None, None, Some("PW-FIELD"))).unwrap();
        let text = format_tree_text(&kept);
        assert!(text.contains("[ref=e2]") && !text.contains("[ref=e1]"), "{text}");
        // A parent that matched as well is kept once.
        let (kept, matched) = filter_nodes(&nodes, &filter(None, Some("Notes|Save"), None)).unwrap();
        assert_eq!((matched, kept.len()), (2, 2));
    }

    #[test]
    fn filter_rejects_a_bad_regex_and_an_empty_filter_means_no_filter() {
        let nodes = sample_nodes();
        let err = filter_nodes(&nodes, &filter(None, Some("("), None)).unwrap_err();
        assert!(err.contains("nameRegex"), "{err}");
        assert!(filter(None, None, None).is_empty());
        assert!(filter(Some(" "), Some(""), None).is_empty());
        assert!(!filter(Some("button"), None, None).is_empty());
    }

    #[test]
    fn builds_hit_element_with_selector_and_hint() {
        let nodes = sample_nodes();
        let hit = hit_element_from_node(&nodes[1], 42).expect("hit button");
        assert_eq!(hit.name.as_deref(), Some("Save"));
        assert_eq!(hit.identifier.as_deref(), Some("save-btn"));
        assert_eq!(hit.actions, vec!["press"]);
        assert_eq!(
            hit.selector,
            Some(ElementSelector {
                role: Some("button".into()),
                name: Some("Save".into()),
                identifier: Some("save-btn".into()),
            })
        );
        assert!(hit.hint.contains("selector"));
        assert!(hit.hint.contains("element_action"));

        // Plain unnamed root window should not spam hit hints.
        let bare_window = UIElement { name: None, actions: vec![], ..nodes[0].clone() };
        assert!(hit_element_from_node(&bare_window, 42).is_none());
    }
}
