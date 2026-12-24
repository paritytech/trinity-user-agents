/// Who the chat is with, as the Top bar shows it.
public struct ChatHeaderConfiguration: Hashable {
    public let avatarViewModel: AvatarViewModel
    /// Loaded over ``avatarViewModel``, which shows until it arrives.
    public let icon: AnyImageViewModel?
    public let username: String

    public init(avatarViewModel: AvatarViewModel, icon: AnyImageViewModel? = nil, username: String) {
        self.avatarViewModel = avatarViewModel
        self.icon = icon
        self.username = username
    }
}
