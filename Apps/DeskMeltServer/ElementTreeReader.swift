import AppKit
@preconcurrency import ApplicationServices
import DMInput
import DMProtocol
import Foundation
import Synchronization

/// Reads accessible UI element trees and executes accessibility actions for `ClientSession`.
enum ElementTreeReader {
    static let defaultMaxNodes = 500
    static let maxAllowedNodes = 2000
    static let maxValueLength = 512
    private static let axTimeoutSeconds: Float = 0.25
    private static let totalBudgetSeconds: TimeInterval = 1.5

    enum Failure: Error {
        case notTrusted
        case windowNotFound
        case displayRequiresAt
        case noElementAtPoint
        case noWindowAtPoint
        case staleGeneration
        case unknownElementID
        case disabled

        var message: String {
            switch self {
            case .notTrusted: "Accessibility permission not granted on the remote Mac"
            case .windowNotFound: "Target window is no longer available in Accessibility"
            case .displayRequiresAt: "Display stream element lookup requires an 'at' coordinate"
            case .noElementAtPoint: "No accessible element found at the requested coordinate"
            case .noWindowAtPoint: "No window holds the element at the requested coordinate (for example the menu bar)"
            case .staleGeneration: "Stale element generation; capture a fresh snapshot"
            case .unknownElementID: "Element ID does not exist in this snapshot"
            case .disabled: "Target element is disabled"
            }
        }
    }

    /// Thread-safe per-stream cache binding `(streamID, generation, elementID)` to live `AXUIElement` references.
    final class SnapshotStore: @unchecked Sendable {
        private struct Entry {
            var generation: UInt64
            var windowID: CGWindowID
            var isDisplay: Bool
            var windowFrame: CGRect
            var elements: [UInt32: AXUIElement]
        }

        private struct State {
            var nextGeneration: UInt64 = 1
            var entries: [UInt32: Entry] = [:]
        }

        private let state = Mutex(State())

        func store(streamID: UInt32, windowID: CGWindowID, isDisplay: Bool, windowFrame: CGRect,
                   elements: [UInt32: AXUIElement]) -> UInt64 {
            state.withLock { state in
                let generation = state.nextGeneration
                state.nextGeneration &+= 1
                if state.nextGeneration == 0 { state.nextGeneration = 1 }
                state.entries[streamID] = Entry(
                    generation: generation, windowID: windowID, isDisplay: isDisplay,
                    windowFrame: windowFrame, elements: elements)
                return generation
            }
        }

        func lookup(streamID: UInt32, generation: UInt64, elementID: UInt32,
                    windowID: CGWindowID, isDisplay: Bool, windowFrame: CGRect) -> Result<AXUIElement, Failure> {
            state.withLock { state in
                guard let entry = state.entries[streamID], entry.generation == generation else {
                    return .failure(.staleGeneration)
                }
                if !entry.isDisplay && (isDisplay || entry.windowID != windowID || entry.windowFrame != windowFrame) {
                    state.entries.removeValue(forKey: streamID)
                    return .failure(.staleGeneration)
                }
                guard let element = entry.elements[elementID] else {
                    return .failure(.unknownElementID)
                }
                return .success(element)
            }
        }

        func invalidate(streamID: UInt32) {
            state.withLock { _ = $0.entries.removeValue(forKey: streamID) }
        }

        func clearAll() {
            state.withLock { $0.entries.removeAll() }
        }
    }

    static func read(target: InputInjector.Target, query: ElementQuery, cache: SnapshotStore?) -> Result<ElementSnapshot, Failure> {
        guard AXWindowController.isTrusted else { return .failure(.notTrusted) }

        let maxNodes = effectiveMaxNodes(query.maxNodes)
        let maxDepth = query.maxDepth.map(Int.init)
        let shouldCache = query.cache ?? true
        let deadline = Date().addingTimeInterval(totalBudgetSeconds)

        let rootElement: AXUIElement
        let originFrame: CGRect
        let isDisplay = target.displayFrame != nil

        if isDisplay {
            guard let at = query.at else { return .failure(.displayRequiresAt) }
            originFrame = target.frameHint
            let global = CoordinateMapper.globalPoint(at, in: originFrame)
            let systemWide = AXUIElementCreateSystemWide()
            AXUIElementSetMessagingTimeout(systemWide, axTimeoutSeconds)
            var hit: AXUIElement?
            guard AXUIElementCopyElementAtPosition(systemWide, Float(global.x), Float(global.y), &hit) == .success,
                  let hit else {
                return .failure(.noElementAtPoint)
            }
            AXUIElementSetMessagingTimeout(hit, axTimeoutSeconds)
            if query.scope == .window {
                guard let window = enclosingWindow(of: hit) else { return .failure(.noWindowAtPoint) }
                AXUIElementSetMessagingTimeout(window, axTimeoutSeconds)
                rootElement = window
            } else {
                rootElement = deepestChild(from: hit, at: global) ?? hit
            }
        } else {
            guard let windowElement = AXWindowController.element(
                windowID: target.windowID, processID: target.processID, frameHint: target.frameHint) else {
                return .failure(.windowNotFound)
            }
            AXUIElementSetMessagingTimeout(windowElement, axTimeoutSeconds)
            originFrame = AXWindowController.frame(of: windowElement) ?? target.frameHint

            if let at = query.at {
                let global = CoordinateMapper.globalPoint(at, in: originFrame)
                let appElement = AXUIElementCreateApplication(target.processID)
                AXUIElementSetMessagingTimeout(appElement, axTimeoutSeconds)
                var hit: AXUIElement?
                if AXUIElementCopyElementAtPosition(appElement, Float(global.x), Float(global.y), &hit) == .success,
                   let hit, belongsToWindow(hit, windowID: target.windowID, windowElement: windowElement) {
                    AXUIElementSetMessagingTimeout(hit, axTimeoutSeconds)
                    rootElement = deepestChild(from: hit, at: global) ?? hit
                } else if let descendant = deepestChild(from: windowElement, at: global) {
                    rootElement = descendant
                } else {
                    return .failure(.noElementAtPoint)
                }
            } else {
                rootElement = windowElement
            }
        }

        var seen: [CFHashCode: [AXUIElement]] = [:]
        var queue: [(element: AXUIElement, parentID: UInt32?, depth: Int)] = [(rootElement, nil, 0)]
        var queueHead = 0
        var nodes: [UIElement] = []
        var elements: [UInt32: AXUIElement] = [:]
        var truncated = false

        while queueHead < queue.count {
            if Date() >= deadline || nodes.count >= maxNodes {
                truncated = true
                break
            }
            let (current, parentID, depth) = queue[queueHead]
            queueHead += 1

            let hash = CFHash(current)
            if seen[hash]?.contains(where: { CFEqual($0, current) }) == true {
                continue
            }
            seen[hash, default: []].append(current)

            AXUIElementSetMessagingTimeout(current, axTimeoutSeconds)
            let nodeID = UInt32(nodes.count)
            let element = buildUIElement(id: nodeID, parentID: parentID, element: current, origin: originFrame.origin)
            nodes.append(element)
            if shouldCache {
                elements[nodeID] = current
            }

            let children = childElements(of: current)
            if !children.isEmpty {
                if let maxDepth, depth >= maxDepth {
                    truncated = true
                } else {
                    for child in children {
                        queue.append((child, nodeID, depth + 1))
                    }
                }
            }
        }

        let generation: UInt64 = if shouldCache, let cache {
            cache.store(streamID: target.streamID, windowID: target.windowID, isDisplay: isDisplay,
                        windowFrame: target.frameHint, elements: elements)
        } else {
            0
        }
        return .success(ElementSnapshot(generation: generation, nodes: nodes, truncated: truncated))
    }

    static func perform(_ action: ElementAction, on element: AXUIElement) -> String? {
        AXUIElementSetMessagingTimeout(element, axTimeoutSeconds)
        if let enabled = boolAttribute(kAXEnabledAttribute, of: element), !enabled {
            return Failure.disabled.message
        }
        let error: AXError = switch action {
        case .press, .toggle:
            AXUIElementPerformAction(element, kAXPressAction as CFString)
        case .focus:
            AXUIElementSetAttributeValue(element, kAXFocusedAttribute as CFString, kCFBooleanTrue)
        case .setValue(let text):
            AXUIElementSetAttributeValue(element, kAXValueAttribute as CFString, text as CFString)
        case .expand:
            setExpanded(true, on: element)
        case .collapse:
            setExpanded(false, on: element)
        case .select:
            selectElement(element)
        case .showMenu:
            AXUIElementPerformAction(element, kAXShowMenuAction as CFString)
        case .increment:
            AXUIElementPerformAction(element, kAXIncrementAction as CFString)
        case .decrement:
            AXUIElementPerformAction(element, kAXDecrementAction as CFString)
        case .scrollIntoView:
            AXUIElementPerformAction(element, "AXScrollToVisible" as CFString)
        }
        return error == .success ? nil : "Accessibility action failed (AXError \(error.rawValue))"
    }

    // MARK: - Helpers (internal for tests)

    static func normalizeRole(axRole: String?, axSubrole: String?) -> String {
        switch axRole {
        case kAXWindowRole:
            switch axSubrole {
            case kAXDialogSubrole, kAXSystemDialogSubrole: "dialog"
            case kAXSheetRole: "sheet"
            default: "window"
            }
        case kAXButtonRole, kAXMenuButtonRole: "button"
        case kAXPopUpButtonRole, kAXComboBoxRole: "comboBox"
        case kAXCheckBoxRole: "checkBox"
        case kAXRadioButtonRole:
            axSubrole == "AXTabButton" ? "tab" : "radioButton"
        case kAXTextFieldRole: "textField"
        case kAXTextAreaRole: "textArea"
        case "AXLink": "link"
        case kAXSliderRole: "slider"
        case kAXMenuRole, kAXMenuBarRole: "menu"
        case kAXMenuItemRole, kAXMenuBarItemRole: "menuItem"
        case kAXTabGroupRole: "tabGroup"
        case kAXRadioGroupRole:
            axSubrole == kAXTabGroupRole ? "tabGroup" : "group"
        case kAXListRole: "list"
        case kAXOutlineRole: "tree"
        case kAXTableRole: "table"
        case kAXRowRole:
            axSubrole == kAXOutlineRowSubrole ? "treeItem" : "listItem"
        case kAXCellRole: "listItem"
        case kAXToolbarRole: "toolbar"
        case kAXScrollAreaRole: "scrollArea"
        case kAXStaticTextRole: "staticText"
        case kAXImageRole: "image"
        case kAXGroupRole, kAXSplitGroupRole, kAXLayoutAreaRole: "group"
        case kAXSheetRole, kAXDrawerRole: "sheet"
        default: "unknown"
        }
    }

    /// The query's node limit within 1...2000, 500 when it gives none.
    // parity: P-element-limits
    static func effectiveMaxNodes(_ requested: UInt32?) -> Int {
        max(1, min(requested.map(Int.init) ?? defaultMaxNodes, maxAllowedNodes))
    }

    /// At most `limit` Unicode scalars (not characters), so that both servers send the same text.
    // parity: P-element-limits
    static func truncateValue(_ value: String, limit: Int = maxValueLength) -> String {
        guard value.unicodeScalars.count > limit else { return value }
        return String(String.UnicodeScalarView(value.unicodeScalars.prefix(limit)))
    }

    // MARK: - Private AX inspection

    private static func buildUIElement(id: UInt32, parentID: UInt32?, element: AXUIElement, origin: CGPoint) -> UIElement {
        let rawRole = stringAttribute(kAXRoleAttribute, of: element)
        let rawSubrole = stringAttribute(kAXSubroleAttribute, of: element)
        let role = normalizeRole(axRole: rawRole, axSubrole: rawSubrole)
        let platformRole = if rawRole != nil, let rawSubrole, rawSubrole == kAXSecureTextFieldSubrole {
            rawSubrole
        } else {
            rawRole ?? "unknown"
        }
        let isPassword = rawRole == kAXSecureTextFieldSubrole || rawSubrole == kAXSecureTextFieldSubrole

        let absFrame = AXWindowController.frame(of: element) ?? .zero
        let frame = CGRect(x: absFrame.origin.x - origin.x, y: absFrame.origin.y - origin.y,
                           width: absFrame.width, height: absFrame.height)

        let description = nonEmpty(stringAttribute(kAXDescriptionAttribute, of: element))
        let name = nonEmpty(stringAttribute(kAXTitleAttribute, of: element))
            ?? nonEmpty(stringAttribute("AXLabelValue", of: element))
            ?? titleFromLabelElement(of: element)
            ?? description
        let identifier = nonEmpty(stringAttribute(kAXIdentifierAttribute, of: element))
        let value: String? = isPassword ? nil : stringifiedValue(of: element).map { truncateValue($0) }
        let isEnabled = boolAttribute(kAXEnabledAttribute, of: element) ?? true
        let isFocused = boolAttribute(kAXFocusedAttribute, of: element)
        let isSelected = boolAttribute(kAXSelectedAttribute, of: element)
        let isExpanded = boolAttribute(kAXExpandedAttribute, of: element)
        let isChecked: Bool? = if role == "checkBox" || role == "radioButton" {
            boolAttribute(kAXValueAttribute, of: element)
        } else if role == "menuItem" {
            nonEmpty(stringAttribute(kAXMenuItemMarkCharAttribute, of: element)) != nil ? true : nil
        } else {
            nil
        }

        let actions = supportedActions(of: element, role: role, isPassword: isPassword)
        return UIElement(
            id: id, parent: parentID, role: role, platformRole: platformRole,
            name: name, value: value, identifier: identifier, description: description,
            frame: frame, isEnabled: isEnabled, isFocused: isFocused,
            isSelected: isSelected, isChecked: isChecked, isExpanded: isExpanded,
            actions: actions)
    }

    private static func supportedActions(of element: AXUIElement, role: String, isPassword: Bool) -> [ElementAction] {
        var result: [ElementAction] = []
        var namesRef: CFArray?
        let rawNames: [String] = if AXUIElementCopyActionNames(element, &namesRef) == .success,
                                    let array = namesRef as? [String] {
            array
        } else {
            []
        }
        let nameSet = Set(rawNames)
        if nameSet.contains(kAXPressAction) {
            result.append(.press)
            if role == "checkBox" { result.append(.toggle) }
        }
        if nameSet.contains(kAXShowMenuAction) { result.append(.showMenu) }
        if nameSet.contains(kAXIncrementAction) { result.append(.increment) }
        if nameSet.contains(kAXDecrementAction) { result.append(.decrement) }
        if nameSet.contains("AXScrollToVisible") { result.append(.scrollIntoView) }
        if isSettable(kAXFocusedAttribute, of: element) { result.append(.focus) }
        if !isPassword && isSettable(kAXValueAttribute, of: element) { result.append(.setValue("")) }
        if isSettable(kAXExpandedAttribute, of: element) {
            result.append(.expand)
            result.append(.collapse)
        }
        if isSettable(kAXSelectedAttribute, of: element) || role == "tab" {
            result.append(.select)
        }
        return result
    }

    private static func setExpanded(_ expanded: Bool, on element: AXUIElement) -> AXError {
        let error = AXUIElementSetAttributeValue(element, kAXExpandedAttribute as CFString, expanded ? kCFBooleanTrue : kCFBooleanFalse)
        if error == .success { return .success }
        return AXUIElementPerformAction(element, kAXPressAction as CFString)
    }

    private static func selectElement(_ element: AXUIElement) -> AXError {
        let error = AXUIElementSetAttributeValue(element, kAXSelectedAttribute as CFString, kCFBooleanTrue)
        if error == .success { return .success }
        return AXUIElementPerformAction(element, kAXPressAction as CFString)
    }

    /// The window that holds `element` (the element itself when it is a window), nil for what has none, such as the menu
    /// bar. `kAXWindowAttribute` is not answered by every element (the right pane's scroll area of System Settings gave
    /// nothing), so the parents are walked up as well, to a window or to the top.
    private static func enclosingWindow(of element: AXUIElement) -> AXUIElement? {
        var current = element
        for _ in 0..<40 {
            if stringAttribute(kAXRoleAttribute, of: current) == kAXWindowRole as String { return current }
            if let window = elementAttribute(kAXWindowAttribute, of: current) { return window }
            guard let parent = elementAttribute(kAXParentAttribute, of: current) else { return nil }
            AXUIElementSetMessagingTimeout(parent, axTimeoutSeconds)
            current = parent
        }
        return nil
    }

    private static func elementAttribute(_ attribute: String, of element: AXUIElement) -> AXUIElement? {
        var ref: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &ref) == .success,
              let ref, CFGetTypeID(ref) == AXUIElementGetTypeID() else {
            return nil
        }
        return (ref as! AXUIElement)
    }

    private static func belongsToWindow(_ element: AXUIElement, windowID: CGWindowID, windowElement: AXUIElement) -> Bool {
        if CFEqual(element, windowElement) { return true }
        var ref: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXWindowAttribute as CFString, &ref) == .success,
              let ref, CFGetTypeID(ref) == AXUIElementGetTypeID() else {
            return false
        }
        let ownerWindow = ref as! AXUIElement
        if CFEqual(ownerWindow, windowElement) { return true }
        return AXWindowController.windowID(of: ownerWindow) == windowID
    }

    private static func deepestChild(from element: AXUIElement, at point: CGPoint) -> AXUIElement? {
        var current = element
        var currentArea = AXWindowController.frame(of: current).map { $0.width * $0.height } ?? .greatestFiniteMagnitude
        for _ in 0..<12 {
            let children = childElements(of: current)
            guard let next = children.first(where: { child in
                guard let frame = AXWindowController.frame(of: child), frame.width > 0, frame.height > 0 else {
                    return false
                }
                return frame.contains(point) && (frame.width * frame.height) <= currentArea
            }) else {
                break
            }
            if CFEqual(next, current) { break }
            current = next
            currentArea = AXWindowController.frame(of: current).map { $0.width * $0.height } ?? currentArea
        }
        return CFEqual(current, element) ? nil : current
    }

    private static func childElements(of element: AXUIElement) -> [AXUIElement] {
        var ref: CFTypeRef?
        if AXUIElementCopyAttributeValue(element, kAXChildrenAttribute as CFString, &ref) == .success,
           let children = ref as? [AXUIElement] {
            return children
        }
        return []
    }

    private static func titleFromLabelElement(of element: AXUIElement) -> String? {
        var ref: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXTitleUIElementAttribute as CFString, &ref) == .success,
              let ref, CFGetTypeID(ref) == AXUIElementGetTypeID() else {
            return nil
        }
        let label = ref as! AXUIElement
        return nonEmpty(stringAttribute(kAXValueAttribute, of: label))
            ?? nonEmpty(stringAttribute(kAXTitleAttribute, of: label))
    }

    private static func stringAttribute(_ attribute: String, of element: AXUIElement) -> String? {
        var ref: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &ref) == .success else { return nil }
        return ref as? String
    }

    private static func boolAttribute(_ attribute: String, of element: AXUIElement) -> Bool? {
        var ref: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &ref) == .success, let ref else { return nil }
        if let bool = ref as? Bool { return bool }
        if let number = ref as? NSNumber { return number.boolValue }
        return nil
    }

    private static func stringifiedValue(of element: AXUIElement) -> String? {
        var ref: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXValueAttribute as CFString, &ref) == .success, let ref else {
            return nil
        }
        if let str = ref as? String { return str.isEmpty ? nil : str }
        if let number = ref as? NSNumber { return number.stringValue }
        return nil
    }

    private static func isSettable(_ attribute: String, of element: AXUIElement) -> Bool {
        var settable = DarwinBoolean(false)
        return AXUIElementIsAttributeSettable(element, attribute as CFString, &settable) == .success && settable.boolValue
    }

    private static func nonEmpty(_ text: String?) -> String? {
        guard let text, !text.isEmpty else { return nil }
        return text
    }
}
