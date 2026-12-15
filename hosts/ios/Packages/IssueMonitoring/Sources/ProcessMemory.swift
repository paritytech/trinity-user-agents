import Foundation
import os

public struct ProcessMemory: Sendable {
    let footprintBytes: UInt64?
    /// How much the app can still allocate before iOS kills it. The simulator reports 0.
    let headroomBytes: UInt64

    public var logLine: String {
        [
            footprintBytes.map { "process=\($0 / 1_000_000)MB" },
            "headroom=\(headroomBytes / 1_000_000)MB"
        ]
        .compactMap { $0 }
        .joined(separator: " ")
    }
}

public protocol ProcessMemoryReading: Sendable {
    func read() -> ProcessMemory
}

public struct ProcessMemoryReader: ProcessMemoryReading {
    public init() {}

    public func read() -> ProcessMemory {
        let taskInfo = machInfo(task_vm_info_data_t()) {
            task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, $1)
        }

        return ProcessMemory(
            footprintBytes: taskInfo?.phys_footprint,
            headroomBytes: UInt64(os_proc_available_memory())
        )
    }
}

func machInfo<Info>(
    _ empty: Info,
    fetch: (UnsafeMutablePointer<integer_t>, UnsafeMutablePointer<mach_msg_type_number_t>) -> kern_return_t
) -> Info? {
    var info = empty
    var count = mach_msg_type_number_t(MemoryLayout<Info>.size / MemoryLayout<integer_t>.size)
    let result = withUnsafeMutablePointer(to: &info) {
        $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { fetch($0, &count) }
    }
    return result == KERN_SUCCESS ? info : nil
}
