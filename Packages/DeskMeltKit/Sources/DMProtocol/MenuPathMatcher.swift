// parity: P-menu-path
/// Finds one step of a remote menu path on the server (the Windows server uses `dm_core::menu_path`). Both pass the
/// cases of `Tests/Fixtures/server/menu-path.json`.
public enum MenuPathMatcher {
    /// The position, among `items` (each its own index and title, in order), of the item `step` names. An item whose
    /// index and title both match wins; if the menu changed, only a title that no sibling shares is safe: a changed
    /// menu must never press an unrelated or ambiguous command.
    public static func position(of step: MenuPathElement, in items: [(index: Int, title: String)]) -> Int? {
        if let exact = items.firstIndex(where: { $0.index == step.index && $0.title == step.title }) {
            return exact
        }
        let matches = items.indices.filter { items[$0].title == step.title }
        return matches.count == 1 ? matches[0] : nil
    }
}
