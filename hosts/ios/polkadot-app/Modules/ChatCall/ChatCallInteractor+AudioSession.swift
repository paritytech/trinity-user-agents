import Foundation

private extension CallAudioRoute {
    // Tuned on a device to match the loudness of a native call on the loudspeaker.
    var remoteAudioGain: Double {
        self == .builtInSpeaker ? 4 : 1
    }
}

extension ChatCallInteractor {
    func observeAudioRoute() {
        audioRouteTask?.cancel()
        audioRouteTask = Task { [weak self] in
            guard let sequence = self?.audioSessionManager.observeRouteState() else {
                return
            }
            do {
                for try await state in sequence {
                    await self?.callEngine.setRemoteAudioGain(state.selectedRoute?.remoteAudioGain ?? 1)
                    await self?.presenter?.didUpdateAudioRoute(state)
                }
            } catch {
                self?.logger.error("Audio route task failure: \(error.localizedDescription)")
            }
        }
    }

    func observeAudioSessionActivity() {
        audioSessionActivityTask = Task { [weak self] in
            guard let sequence = self?.audioSessionManager.observeIsSessionActive() else {
                return
            }
            do {
                for try await isActive in sequence {
                    await self?.ringbackController.didChangeAudioSessionActive(isActive)
                }
            } catch {
                self?.logger.error("Audio session activity task failure: \(error.localizedDescription)")
            }
        }
    }
}
