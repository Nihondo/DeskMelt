import DMInput
import Foundation
@preconcurrency import GameController

extension GamepadState {
    /// What an extended gamepad (Xbox, DualShock, DualSense, Switch Pro and the others the system knows) holds.
    public init(_ gamepad: GCExtendedGamepad) {
        var buttons: GamepadButtons = []
        func note(_ input: GCControllerButtonInput?, _ button: GamepadButtons) {
            if input?.isPressed == true { buttons.insert(button) }
        }
        note(gamepad.buttonA, .a)
        note(gamepad.buttonB, .b)
        note(gamepad.buttonX, .x)
        note(gamepad.buttonY, .y)
        note(gamepad.leftShoulder, .leftShoulder)
        note(gamepad.rightShoulder, .rightShoulder)
        note(gamepad.buttonOptions, .back)
        note(gamepad.buttonMenu, .start)
        note(gamepad.buttonHome, .guide)
        note(gamepad.leftThumbstickButton, .leftStickButton)
        note(gamepad.rightThumbstickButton, .rightStickButton)
        note(gamepad.dpad.up, .dpadUp)
        note(gamepad.dpad.down, .dpadDown)
        note(gamepad.dpad.left, .dpadLeft)
        note(gamepad.dpad.right, .dpadRight)
        self.init(buttons: buttons,
                  leftTrigger: gamepad.leftTrigger.value,
                  rightTrigger: gamepad.rightTrigger.value,
                  leftStick: GamepadStick(x: gamepad.leftThumbstick.xAxis.value, y: gamepad.leftThumbstick.yAxis.value),
                  rightStick: GamepadStick(x: gamepad.rightThumbstick.xAxis.value, y: gamepad.rightThumbstick.yAxis.value))
    }
}

/// The game controllers the system recognizes, and the on-screen pad, read as one pad (`GamepadState.merged`). The
/// system finds and connects the controllers; this only listens to them.
///
/// The controllers report on a queue of their own. A state reaches the main actor's `onChange` (the pad as keys,
/// `GamepadKeySender`) after a hop to the main queue, and the direct sink (the pad as a pad, sent to a server that has
/// a virtual controller, G-45) without one, so that a busy main thread does not delay it.
///
/// While the app is not active the system delivers nothing, so a button let go meanwhile would stay down: `suspend()`
/// gives the neutral state (everything let go) and `resume()` reads the controllers again.
@MainActor
public final class GamepadMonitor {
    public static let shared = GamepadMonitor()

    /// Called with the merged state whenever it changes.
    public var onChange: ((GamepadState) -> Void)?
    /// Called when a controller connects or disconnects.
    public var onControllersChanged: (() -> Void)?

    public private(set) var state = GamepadState.neutral
    /// The names of the connected controllers that have the extended layout.
    public var controllerNames: [String] {
        GCController.controllers().filter { $0.extendedGamepad != nil }.map { $0.vendorName ?? "Game Controller" }
    }

    private let core = GamepadCore()
    private var deliveredVersion: UInt64 = 0
    private var isStarted = false
    private var observers: [any NSObjectProtocol] = []
    private static let controllerQueue = DispatchQueue(label: "com.dmng.deskmelt.gamepad", qos: .userInteractive)

    public init() {}

    /// Starts listening: controllers connected now and later.
    public func start() {
        guard !isStarted else { return }
        isStarted = true
        #if os(macOS)
        // A remote window can be key while a Dock proxy is the active app (`DockProxyManager`); the forwarder decides
        // where input goes, so the events are taken in the background too.
        GCController.shouldMonitorBackgroundEvents = true
        #endif
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: .GCControllerDidConnect, object: nil, queue: .main) { [weak self] note in
            guard let controller = note.object as? GCController else { return }
            MainActor.assumeIsolated { self?.attach(controller) }
        })
        observers.append(center.addObserver(forName: .GCControllerDidDisconnect, object: nil, queue: .main) { [weak self] note in
            guard let controller = note.object as? GCController else { return }
            MainActor.assumeIsolated { self?.detach(controller) }
        })
        GCController.controllers().forEach(attach)
    }

    /// Where every merged state also goes at once, on the queue it changed on (the controllers' or the main one), in
    /// order. A new sink gets the current state right away if there is a pad (a controller, or the on-screen pad
    /// shown), and again when the first pad appears, so that the server can show its virtual controller before the
    /// first button is pressed. It must not call back into the monitor.
    public func setDirectSink(_ sink: (@Sendable (GamepadState) -> Void)?) {
        core.setSink(sink)
    }

    /// Whether the on-screen pad is shown (it counts as a pad for the direct sink even while nothing is touched).
    public func setVirtualPadShown(_ isShown: Bool) {
        apply { $0.hasVirtualPad = isShown }
    }

    /// The on-screen pad's state (iPad, iPhone).
    public func setVirtualState(_ state: GamepadState) {
        apply { $0.virtual = state }
    }

    /// The app is no longer active: everything counts as let go until `resume()`.
    public func suspend() {
        apply { $0.isSuspended = true }
    }

    /// The app is active again: the controllers are read as they are now.
    public func resume() {
        var states: [ObjectIdentifier: GamepadState] = [:]
        for controller in GCController.controllers() {
            guard let gamepad = controller.extendedGamepad else { continue }
            states[ObjectIdentifier(controller)] = GamepadState(gamepad)
        }
        apply {
            $0.isSuspended = false
            for (id, state) in states where $0.controllers[id] != nil { $0.controllers[id]?.state = state }
        }
    }

    func attach(_ controller: GCController) {
        guard let gamepad = controller.extendedGamepad else { return }
        let id = ObjectIdentifier(controller)
        let generation = UUID()
        apply { $0.controllers[id] = GamepadCore.Controller(generation: generation, state: GamepadState(gamepad)) }
        controller.handlerQueue = Self.controllerQueue
        gamepad.valueChangedHandler = { @Sendable [weak self, core] gamepad, _ in
            let state = GamepadState(gamepad)
            guard let change = core.update({ sources in
                // Clearing the handler cannot cancel a callback already running or queued. A reconnect of the same
                // object is a new source too: only this registration may update it, checked inside the core's lock.
                guard sources.controllers[id]?.generation == generation else { return }
                sources.controllers[id]?.state = state
            }) else { return }
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self?.deliver(change) }
            }
        }
        // Read again after installing the handler so a change during registration is not missed.
        apply { sources in
            guard sources.controllers[id]?.generation == generation else { return }
            sources.controllers[id]?.state = GamepadState(gamepad)
        }
        onControllersChanged?()
    }

    func detach(_ controller: GCController) {
        let id = ObjectIdentifier(controller)
        apply { $0.controllers[id] = nil }
        controller.extendedGamepad?.valueChangedHandler = nil
        onControllersChanged?()
    }

    /// A change made on the main actor, published before this returns.
    private func apply(_ change: (inout GamepadCore.Sources) -> Void) {
        if let change = core.update(change) { deliver(change) }
    }

    /// Changes come from two queues, so one may arrive after a newer one: the newest wins.
    private func deliver(_ change: GamepadCore.Change) {
        guard change.version > deliveredVersion else { return }
        deliveredVersion = change.version
        state = change.state
        onChange?(change.state)
    }
}

/// The pads' states and their merged state, shared by the controllers' queue and the main actor.
private final class GamepadCore: @unchecked Sendable {
    struct Controller {
        let generation: UUID
        var state: GamepadState
    }

    struct Sources {
        var controllers: [ObjectIdentifier: Controller] = [:]
        var virtual = GamepadState.neutral
        var hasVirtualPad = false
        var isSuspended = false

        var merged: GamepadState {
            isSuspended ? .neutral : controllers.values.reduce(virtual) { $0.merged(with: $1.state) }
        }

        var hasPads: Bool { !controllers.isEmpty || hasVirtualPad }
    }

    struct Change: Sendable {
        var state: GamepadState
        /// Counts the changes of the merged state.
        var version: UInt64
    }

    private let lock = NSLock()
    private var sources = Sources()
    private var merged = GamepadState.neutral
    private var version: UInt64 = 0
    private var sink: (@Sendable (GamepadState) -> Void)?

    /// Applies `change` and returns the merged state if it is another one now. The sink is called inside the lock, so
    /// that it gets the states of both queues in the order they happened.
    func update(_ change: (inout Sources) -> Void) -> Change? {
        lock.lock()
        defer { lock.unlock() }
        let hadPads = sources.hasPads
        change(&sources)
        let state = sources.merged
        let isChanged = state != merged
        if isChanged {
            merged = state
            version += 1
        }
        if isChanged || (!hadPads && sources.hasPads) { sink?(state) }
        return isChanged ? Change(state: state, version: version) : nil
    }

    func setSink(_ sink: (@Sendable (GamepadState) -> Void)?) {
        lock.lock()
        defer { lock.unlock() }
        self.sink = sink
        if sources.hasPads || merged != .neutral { sink?(merged) }
    }
}

/// Sends a pad's states to the window input goes to as keys and mouse buttons, bound by the profile of that window's
/// app (`GamepadKeyMapper`). The owner releases everything before input moves to another window.
///
/// With a direct output (`setDirectOutput`) the pad goes to the server as a pad instead, straight from the monitor
/// (`GamepadMonitor.setDirectSink`), and no keys are sent.
@MainActor
public final class GamepadKeySender {
    /// Sends to the window input goes to.
    public var send: ((InputEvent) -> Void)?
    /// Where clicks act in that window; its middle when nil.
    public var pointerPosition: (() -> NormalizedPoint?)?
    /// Modifiers held by other means (the key palette's locked ones), put on what is sent.
    public var baseModifiers: (() -> UInt64)?

    public private(set) var profile: GamepadProfile = .arrowKeys
    private var mapper = GamepadKeyMapper()
    private var state = GamepadState.neutral
    private let monitor: GamepadMonitor
    private var direct: (any GamepadDirectOutput)?
    /// A hidden input destination must neither map keys nor install a direct sink. Disabling releases held keys on
    /// their old destination first. After enabling, set the route before updating with the current pad state.
    public var isEnabled = true {
        didSet {
            guard isEnabled != oldValue else { return }
            if !isEnabled {
                releaseAll()
                removeDirectOutput()
            }
        }
    }

    /// - Parameter monitor: The pads a direct output is fed from.
    public init(monitor: GamepadMonitor = .shared) {
        self.monitor = monitor
    }

    /// Whether the pad goes to the server as a pad.
    public var isDirect: Bool { direct != nil }

    /// Sends the pad as a pad through `output` from now on, or as keys again (nil). The previous output is told that
    /// the pad left it; setting the output it already has changes nothing.
    public func setDirectOutput<Output: GamepadDirectOutput>(_ output: Output?) {
        guard isEnabled else { return }
        guard let output else { return removeDirectOutput() }
        if let current = direct as? Output, current == output { return }
        removeDirectOutput()
        releaseAll()
        direct = output
        monitor.setDirectSink { output.send($0) }
    }

    /// The pad is sent as keys again; the output is told that the pad left it.
    public func removeDirectOutput() {
        guard let previous = direct else { return }
        // No state reaches the output once the sink is gone, so nothing follows its detach.
        monitor.setDirectSink(nil)
        previous.detach()
        direct = nil
    }

    /// Whether the pad holds anything down on the remote machine.
    public var isHolding: Bool { !mapper.isIdle }

    /// Changes the profile; what the old one held is let go first.
    public func setProfile(_ profile: GamepadProfile) {
        guard profile != self.profile else { return }
        releaseAll()
        self.profile = profile
        apply()
    }

    public func update(_ state: GamepadState) {
        self.state = state
        apply()
    }

    /// Lets go of what the pad holds on the window input goes to. Controls still held are pressed again with the next
    /// change of the pad.
    public func releaseAll() {
        mapper.releaseAll(pointer: pointer, baseModifiers: baseModifiers?() ?? 0).forEach { send?($0) }
    }

    private func apply() {
        // As a pad, the controls are no keys; what the mapper held was let go when the output was set.
        guard isEnabled, direct == nil else { return }
        mapper.update(state, profile: profile, pointer: pointer, baseModifiers: baseModifiers?() ?? 0).forEach { send?($0) }
    }

    private var pointer: NormalizedPoint {
        pointerPosition?() ?? NormalizedPoint(x: 0.5, y: 0.5)
    }
}
