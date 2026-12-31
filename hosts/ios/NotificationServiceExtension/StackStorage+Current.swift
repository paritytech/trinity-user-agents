extension StackStorage {
    /// The storage this process opened its stores on. The system can keep the process through an app relaunch, so
    /// ``running(in:)`` may name another stack by then.
    static let current = StackStorage.running()
}
