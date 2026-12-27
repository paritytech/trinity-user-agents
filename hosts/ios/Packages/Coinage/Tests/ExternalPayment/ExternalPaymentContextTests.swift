import Foundation
import os
import Testing
@testable import Coinage

struct ExternalPaymentContextTests {
    /// Tasks that never finish on their own; completion is driven through `onComplete`.
    private final class Starts: @unchecked Sendable {
        private let started = OSAllocatedUnfairLock(initialState: [(id: String, task: Task<Void, Never>)]())

        var ids: [String] { started.withLock { $0.map(\.id) } }

        func task(_ id: String) -> Task<Void, Never>? {
            started.withLock { $0.first { $0.id == id }?.task }
        }

        func execute(_ id: String) -> @Sendable () -> Task<Void, Never> {
            { [started] in
                let task = Task<Void, Never> { try? await Task.sleep(for: .seconds(60)) }
                started.withLock { $0.append((id: id, task: task)) }
                return task
            }
        }
    }

    @Test func runsOnePaymentAtATimeInFifoOrder() async {
        let context = ExternalPaymentContext()
        let starts = Starts()

        await context.scheduleIfNeeded(paymentId: "a", onExecute: starts.execute("a"))
        await context.scheduleIfNeeded(paymentId: "b", onExecute: starts.execute("b"))
        await context.scheduleIfNeeded(paymentId: "c", onExecute: starts.execute("c"))

        #expect(starts.ids == ["a"])
        #expect(await context.currentPaymentId == "a")

        await context.onComplete(paymentId: "a")
        #expect(starts.ids == ["a", "b"])

        await context.onComplete(paymentId: "b")
        #expect(starts.ids == ["a", "b", "c"])

        await context.onComplete(paymentId: "c")
        #expect(await context.currentPaymentId == nil)
    }

    @Test func aCancelledCallerSchedulesNothing() async {
        let context = ExternalPaymentContext()
        let starts = Starts()

        await Task {
            withUnsafeCurrentTask { $0?.cancel() }
            await context.scheduleIfNeeded(paymentId: "a", onExecute: starts.execute("a"))
        }.value

        #expect(starts.ids.isEmpty)
        #expect(await context.currentPaymentId == nil)
    }

    @Test func duplicateSchedulesAreIgnored() async {
        let context = ExternalPaymentContext()
        let starts = Starts()

        await context.scheduleIfNeeded(paymentId: "a", onExecute: starts.execute("a"))
        await context.scheduleIfNeeded(paymentId: "a", onExecute: starts.execute("a"))
        await context.scheduleIfNeeded(paymentId: "b", onExecute: starts.execute("b"))
        await context.scheduleIfNeeded(paymentId: "b", onExecute: starts.execute("b"))
        await context.onComplete(paymentId: "a")
        await context.onComplete(paymentId: "b")

        #expect(starts.ids == ["a", "b"])
    }

    @Test func cancelAllStopsTheCurrentRunAndDropsTheQueue() async {
        let context = ExternalPaymentContext()
        let starts = Starts()

        await context.scheduleIfNeeded(paymentId: "a", onExecute: starts.execute("a"))
        await context.scheduleIfNeeded(paymentId: "b", onExecute: starts.execute("b"))

        await context.cancelAll()

        #expect(starts.ids == ["a"])
        #expect(starts.task("a")?.isCancelled == true)
        #expect(await context.currentPaymentId == nil)

        await context.scheduleIfNeeded(paymentId: "c", onExecute: starts.execute("c"))
        #expect(starts.ids == ["a", "c"])
    }

    @Test func completingAForeignIdIsIgnored() async {
        let context = ExternalPaymentContext()
        let starts = Starts()

        await context.scheduleIfNeeded(paymentId: "a", onExecute: starts.execute("a"))
        await context.onComplete(paymentId: "zzz")

        #expect(await context.currentPaymentId == "a")
    }
}
