@testable import IssueMonitoring

struct StubProcessMemoryReader: ProcessMemoryReading {
    let memory: ProcessMemory

    func read() -> ProcessMemory { memory }
}
