import Foundation
import Testing
@testable import StructuredConcurrency

struct CommandQueueTests {
    @Test("Commands run in submission order, one at a time, even when a handler suspends")
    func commandsRunInOrderWithoutOverlap() async throws {
        let journal = Journal()
        let firstStarted = AsyncValue<Void>()
        let release = AsyncValue<Void>()
        let allDone = AsyncValue<Void>()
        let queue = CommandQueue<Int>()

        queue.start { command in
            await journal.record("start \(command)")
            if command == 1 {
                await firstStarted.signal()
                try? await release.get()
            }
            await journal.record("end \(command)")
            if command == 3 { await allDone.signal() }
        }

        queue.submit(1)
        queue.submit(2)
        queue.submit(3)

        try await firstStarted.get()
        #expect(await journal.entries == ["start 1"])

        await release.signal()
        try await allDone.get()

        #expect(await journal.entries == ["start 1", "end 1", "start 2", "end 2", "start 3", "end 3"])
    }

    @Test("Commands submitted before start are buffered and run in order")
    func commandsBeforeStartAreBuffered() async throws {
        let journal = Journal()
        let done = AsyncValue<Void>()
        let queue = CommandQueue<String>()

        queue.submit("a")
        queue.submit("b")
        queue.start { command in
            await journal.record(command)
            if command == "b" { await done.signal() }
        }

        try await done.get()
        #expect(await journal.entries == ["a", "b"])
    }
}

private actor Journal {
    private(set) var entries: [String] = []

    func record(_ entry: String) {
        entries.append(entry)
    }
}
