/// Names for the core's installation types in an app that has its own types
/// called `InstallationStatus` and `ActiveInstallation`. The app cannot write
/// `TrUAPIHost.InstallationStatus`, because the enum ``TrUAPIHost`` hides the
/// module of the same name.
public typealias TrUAPIInstallationStatus = InstallationStatus
public typealias TrUAPIActiveInstallation = ActiveInstallation
