/// Holds an object without keeping it alive.
public final class WeakBox<Value: AnyObject> {
    public private(set) weak var value: Value?

    public init(_ value: Value) {
        self.value = value
    }
}
