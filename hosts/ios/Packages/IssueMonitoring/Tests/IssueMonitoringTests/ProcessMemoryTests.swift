import Testing
@testable import IssueMonitoring

struct ProcessMemoryTests {
    @Test(arguments: [
        (UInt64?.some(412_000_000), "process=412MB headroom=1380MB"),
        (nil, "headroom=1380MB")
    ])
    func logLineGivesMegabytes(footprintBytes: UInt64?, expected: String) {
        let memory = ProcessMemory(footprintBytes: footprintBytes, headroomBytes: 1_380_000_000)

        #expect(memory.logLine == expected)
    }

    @Test func readsTheFootprintOfThisProcess() throws {
        let footprintBytes = try #require(ProcessMemoryReader().read().footprintBytes)

        #expect(footprintBytes > 0)
    }
}
