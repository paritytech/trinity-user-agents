import Foundation

public extension WorkerTimeSettings {
    /// The time zone and hour cycle the device is set to now.
    static var device: WorkerTimeSettings {
        // The template "j" is the hour as the user's settings show it, and its format
        // names a day period only when that is a twelve hour clock.
        let hourFormat = DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: .autoupdatingCurrent)
        return WorkerTimeSettings(
            timeZone: TimeZone.autoupdatingCurrent.identifier,
            hour12: hourFormat?.contains("a") ?? false
        )
    }
}
