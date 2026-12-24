import Foundation

// parity: P-gamepad-merge
/// Several pads as one (the controllers the system knows and the on-screen pad, `GamepadMonitor`): a button is down when
/// it is down on any, a trigger is pulled as far as the farthest, and each axis of a stick goes as far as the farthest,
/// the first one winning a tie. Each pad comes in already dead-zoned (GameController does that per device), so two small
/// pushes on two pads never add up to a move. Rust: `dm_client_core::gamepad_merge::merged`.
public enum GamepadMerge {
    public static func merged<Sources: Sequence>(_ sources: Sources) -> GamepadState where Sources.Element == GamepadState {
        sources.reduce(GamepadState.neutral) { result, source in
            func farther(_ a: Float, _ b: Float) -> Float { abs(a) >= abs(b) ? a : b }
            return GamepadState(
                buttons: result.buttons.union(source.buttons),
                leftTrigger: max(result.leftTrigger, source.leftTrigger),
                rightTrigger: max(result.rightTrigger, source.rightTrigger),
                leftStick: GamepadStick(x: farther(result.leftStick.x, source.leftStick.x),
                                        y: farther(result.leftStick.y, source.leftStick.y)),
                rightStick: GamepadStick(x: farther(result.rightStick.x, source.rightStick.x),
                                         y: farther(result.rightStick.y, source.rightStick.y)))
        }
    }
}

extension GamepadState {
    /// Two pads as one (`GamepadMerge`).
    public func merged(with other: GamepadState) -> GamepadState {
        GamepadMerge.merged([self, other])
    }
}
