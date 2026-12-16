import AVFoundation
import Foundation
import StructuredConcurrency
import TrUAPIHost
import WebRTC

extension NativeMediaRuntime {
    func queueCreatePeer(sessionId: Data, participantId: Data, offerer: Bool) async throws -> MediaBackendResponse {
        try requireSession(sessionId)
        guard peerGenerations[participantId] == nil else { throw NativeMediaFailure.domain(.invalidState) }
        // Register before enqueueing so removing the participant fences queued work too.
        let generation = UUID()
        peerGenerations[participantId] = generation
        do {
            let rtcConfiguration = try await configuration.makeConnectionConfiguration()
            return try await senderMutations.run {
                try await self.createPeer(
                    sessionId: sessionId,
                    participantId: participantId,
                    offerer: offerer,
                    generation: generation,
                    configuration: rtcConfiguration
                )
            }
        } catch {
            if peerGenerations[participantId] == generation { peerGenerations.removeValue(forKey: participantId) }
            throw error
        }
    }

    func createPeer(
        sessionId: Data,
        participantId: Data,
        offerer: Bool,
        generation: UUID,
        configuration: RTCConfiguration
    ) async throws -> MediaBackendResponse {
        try requireSession(sessionId)
        guard peerGenerations[participantId] == generation else { throw NativeMediaFailure.cancelled }
        guard capture != nil, peers[participantId] == nil, peers.count < 5 else {
            throw NativeMediaFailure.domain(.invalidState)
        }
        guard let connection = try makeNativeMediaPeerConnection(configuration: configuration, create: {
            factory.peerConnection(
                with: $0,
                constraints: RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil),
                delegate: nil
            )
        }) else { throw NativeMediaFailure.domain(.deviceUnavailable) }
        let peer = NativeMediaPeer(
            connection: connection,
            sessionId: sessionId,
            participantId: participantId,
            offerer: offerer,
            logger: logger,
            emit: { [weak self] event in
                Task { @MainActor in
                    guard let self, self.sessionId == sessionId,
                          self.peerGenerations[participantId] == generation else { return }
                    self.emit(event)
                }
            },
            pictures: { [weak self] tracks in
                Task { @MainActor in
                    guard let self, self.sessionId == sessionId,
                          self.peerGenerations[participantId] == generation else { return }
                    self.remotePictures[participantId] = tracks
                    self.refreshPictures()
                }
            }
        )
        peers[participantId] = peer
        do {
            try await peer.start(tracks: capture?.tracks ?? [nil, nil, nil], offerer: offerer)
            try requireSession(sessionId)
            guard peerGenerations[participantId] == generation else { throw NativeMediaFailure.cancelled }
        } catch {
            if peerGenerations[participantId] == generation {
                peerGenerations.removeValue(forKey: participantId)
                peers.removeValue(forKey: participantId)
            }
            await peer.close()
            throw error
        }
        return .done
    }

    func removePeer(_ participantId: Data) async {
        let peer = peers.removeValue(forKey: participantId)
        peerGenerations.removeValue(forKey: participantId)
        remotePictures.removeValue(forKey: participantId)
        surfaces.removeAll {
            guard case let .remote(id, _) = $0.source else { return false }
            return id == participantId
        }
        compositor.removeParticipant(participantId)
        refreshPictures()
        await peer?.close()
    }

    func requireSession(_ id: Data) throws {
        guard !closed, sessionId == id else { throw NativeMediaFailure.domain(.invalidState) }
    }

    func consent(operationId: Data, request: MediaConsentRequest) async throws -> MediaBackendResponse {
        guard !cancelled.contains(operationId), promptOperation == nil else { throw NativeMediaFailure.cancelled }
        if pending[operationId] == nil { pending[operationId] = Pending() }
        promptOperation = operationId
        defer { if promptOperation == operationId { promptOperation = nil } }
        let granted: Bool =
            switch request {
            case let .calling(network, account):
                try await presentation.confirmCalling(network: network, account: account)
            case .microphone:
                try await presentation.confirm(
                    title: String(localized: .Products.mediaPromptMicrophoneTitle),
                    detail: String(localized: .Products.mediaPromptMicrophoneBody(productId: productId))
                )
            case .camera:
                try await presentation.confirm(
                    title: String(localized: .Products.mediaPromptCameraTitle),
                    detail: String(localized: .Products.mediaPromptCameraBody(productId: productId))
                )
            }
        guard !closed, !cancelled.contains(operationId), !Task.isCancelled else { throw NativeMediaFailure.cancelled }
        return .consent(granted: granted)
    }

    func queuePrepare(
        sessionId: Data,
        operationId: Data,
        revision: UInt64,
        tracks: MediaLocalTracks,
        opening: Bool
    ) async throws -> MediaBackendResponse {
        guard !cancelled.contains(operationId) else { throw NativeMediaFailure.cancelled }
        // Register before enqueueing so Cancel/Close can fence queued work too.
        let operation = Pending(sessionId: sessionId, revision: revision)
        operation.preparing = true
        pending[operationId] = operation
        do {
            try await senderMutations.run { @MainActor in
                guard !self.closed, !operation.cancelled, self.pending[operationId] === operation else {
                    throw NativeMediaFailure.cancelled
                }
                if opening {
                    guard self.sessionId == nil, Self.captureOwner == nil || Self.captureOwner == self.owner else {
                        throw NativeMediaFailure.domain(.deviceUnavailable)
                    }
                    Self.captureOwner = self.owner
                    self.sessionId = sessionId
                    self.audioInterrupted = false
                } else {
                    try self.requireSession(sessionId)
                    guard revision > self.intentRevision else { throw NativeMediaFailure.domain(.invalidState) }
                }
            }
            try await preparations.run {
                try await self.prepare(operation: operation, operationId: operationId, tracks: tracks)
            }
            return .done
        } catch {
            if pending[operationId] === operation { pending.removeValue(forKey: operationId) }
            if opening, capture == nil, self.sessionId == sessionId { await closeSession() }
            throw error
        }
    }

    func prepare(operation: Pending, operationId: Data, tracks: MediaLocalTracks) async throws {
        try check(operation, operationId)
        let prepared = NativeMediaCapture(intent: tracks, audio: audioDevice)
        operation.capture = prepared; pending[operationId] = operation
        try presentation.show(pending: true, state: capture?.state(interrupted: audioInterrupted))
        do {
            if tracks.microphone {
                prepared.microphone = try await prepareMicrophone(operation: operation, operationId: operationId)
            }
            if tracks.camera {
                try await prepareCamera(
                    for: prepared,
                    preference: tracks.cameraPreference,
                    operation: operation,
                    operationId: operationId
                )
            }
            try check(operation, operationId)
            if tracks.screen { try await prepareScreen(for: prepared) }
            try check(operation, operationId)
            operation.preparing = false
        } catch {
            prepared.stop(except: capture)
            pending.removeValue(forKey: operationId)
            if let capture {
                try? presentation.show(pending: false, state: capture.state(interrupted: audioInterrupted))
            }
            throw error
        }
    }

    func prepareMicrophone(operation: Pending, operationId: Data) async throws -> RTCAudioTrack {
        try await requireCaptureAccess(for: .audio, operation: operation, operationId: operationId)
        if let existing = capture?.microphone { return existing }

        let source = factory.audioSource(with: RTCMediaConstraints(
            mandatoryConstraints: nil,
            optionalConstraints: nil
        ))
        let track = factory.audioTrack(with: source, trackId: UUID().uuidString)
        track.isEnabled = false
        return track
    }

    func prepareCamera(
        for prepared: NativeMediaCapture,
        preference: MediaCameraKind?,
        operation: Pending,
        operationId: Data
    ) async throws {
        try await requireCaptureAccess(for: .video, operation: operation, operationId: operationId)
        if let existing = capture?.camera {
            prepared.camera = existing
            return
        }

        let camera = NativeMediaCamera(factory: factory)
        prepared.camera = camera
        try await camera.start(preference: preference)
    }

    func prepareScreen(for prepared: NativeMediaCapture) async throws {
        if let existing = capture?.screen {
            prepared.screen = existing
            return
        }

        let screen = try NativeMediaScreen(factory: factory)
        prepared.screen = screen
        screen.onStop = { [weak self] in self?.screenStopped() }
        try await screen.start(presentation: presentation)
    }

    func requireCaptureAccess(for media: AVMediaType, operation: Pending, operationId: Data) async throws {
        let authorized = await authorizeCapture(media)
        try check(operation, operationId)
        guard authorized else { throw NativeMediaFailure.denied }
    }

    func check(_ operation: Pending, _ id: Data) throws {
        guard !closed, !operation.cancelled,
              pending[id] === operation, sessionId == operation.sessionId else { throw NativeMediaFailure.cancelled }
    }

    func commit(_ operationId: Data) async throws -> MediaBackendResponse {
        guard let operation = pending[operationId], let prepared = operation.capture,
              !operation.preparing, !committing else { throw NativeMediaFailure.domain(.invalidState) }
        try check(operation, operationId)
        committing = true
        defer { committing = false }
        let old = capture
        let oldCameraKind = old?.camera?.kind
        do {
            audioDevice.setActive(false)
            try acquireAudio(for: prepared)
            try holdAudioDevice()
            try audioDevice.configure(microphone: prepared.microphone != nil, active: false)
            try await presentation.beginSystemCall()
            try check(operation, operationId)
            // Disable every source while the serialized sender replacements are
            // installed. No newly prepared source sends before the whole set wins.
            old?.setEnabled(false); prepared.setEnabled(false)
            for peer in peers.values {
                try await peer.replace(tracks: prepared.tracks)
                try check(operation, operationId)
            }
            if let camera = prepared.camera, camera === old?.camera, let preference = prepared.intent.cameraPreference {
                try await camera.select(preference)
                try check(operation, operationId)
            }
            try audioDevice.configure(microphone: prepared.microphone != nil, active: !audioInterrupted)
            try presentation.show(pending: false, state: prepared.state(interrupted: audioInterrupted))
            capture = prepared; intentRevision = operation.revision
            pending.removeValue(forKey: operationId)
            old?.stop(except: prepared)
            prepared.setEnabled(true)
            if let preference = prepared.intent.audioPreference { selectRoute(preference) }
            let state = prepared.state(interrupted: audioInterrupted)
            startObservation(); refreshPictures()
            renegotiatePeers(sessionId: operation.sessionId)
            return .localState(state: state)
        } catch {
            if let oldCameraKind { try? await old?.camera?.select(oldCameraKind) }
            if sessionId == operation.sessionId, !closed {
                await restore(old, replacing: prepared)
            } else {
                prepared.stop()
            }
            pending.removeValue(forKey: operationId)
            throw error
        }
    }

    func holdAudioDevice() throws {
        guard audioHold == nil else { return }
        let configuration = RTCConfiguration()
        configuration.sdpSemantics = .unifiedPlan
        audioHold = factory.peerConnection(
            with: configuration,
            constraints: RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil),
            delegate: nil
        )
        guard audioHold != nil else { throw NativeMediaFailure.domain(.deviceUnavailable) }
    }

    func acquireAudio(for capture: NativeMediaCapture) throws {
        try CallAudioSessionManager.shared.acquireMedia(
            owner: owner,
            microphone: capture.microphone != nil,
            speaker: capture.intent.audioPreference == .speaker || capture.intent.camera,
            preempted: { [weak self] in self?.endedByHost() }
        )
    }

    func selectRoute(_ preference: MediaAudioRoute) {
        let route: CallAudioRoute? =
            switch preference {
            case .speaker: .builtInSpeaker
            case .earpiece: .builtInReceiver
            case .headset: CallAudioSessionManager.shared.routeState.availableRoutes.first {
                    if case .external = $0 { true } else { false }
                }
            case .other: nil
            }
        if let route { try? CallAudioSessionManager.shared.selectRoute(route) }
    }

    func renegotiatePeers(sessionId: Data) {
        for peer in peers.values {
            Task { [weak self] in
                do {
                    try await peer.renegotiate()
                } catch {
                    guard let self, self.sessionId == sessionId else { return }
                    await fail(peer, sessionId: sessionId)
                }
            }
        }
    }

    func fail(_ peer: NativeMediaPeer, sessionId: Data) async {
        await emit(.peerStateChanged(sessionId: sessionId, participantId: peer.participantId, state: .failed))
        await peer.close()
    }

    func restore(_ old: NativeMediaCapture?, replacing prepared: NativeMediaCapture) async {
        for peer in peers.values {
            try? await peer.replace(tracks: old?.tracks ?? [nil, nil, nil])
        }
        prepared.stop(except: old)
        capture = old
        guard let old else {
            await closeSession()
            return
        }

        old.setEnabled(true)
        try? acquireAudio(for: old)
        try? audioDevice.configure(microphone: old.microphone != nil, active: !audioInterrupted)
    }

    func cancel(_ id: Data) {
        cancelled.insert(id)
        let operation = pending.removeValue(forKey: id)
        operation?.cancelled = true
        operation?.capture?.stop(except: capture)
        if promptOperation == id { presentation.cancelPrompt(); promptOperation = nil }
        if operation?.capture?.intent.screen == true { presentation.dismissPicker() }
        if capture == nil, sessionId == nil || operation?.sessionId == sessionId {
            presentation.close(); sessionId = nil
            audioDevice.stop()
            audioHold?.close(); audioHold = nil
            CallAudioSessionManager.shared.releaseMedia(owner: owner)
            if Self.captureOwner == owner { Self.captureOwner = nil }
        }
    }

    func picture(_ source: MediaPictureSource) throws -> RTCVideoTrack? {
        switch source {
        case let .local(kind):
            let video = kind == .camera ? capture?.camera?.video : capture?.screen?.video
            return video?.state == .live ? video?.track : nil
        case let .remote(participantId, kind):
            // Admission is checked by the core before the handshake creates a peer.
            return remotePictures[participantId]?[kind == .camera ? 0 : 1]
        }
    }

    func refreshPictures() {
        guard !surfaces.isEmpty else { compositor.clear(); return }
        // Internal refresh does not consume a public layout revision.
        compositor.refresh(track: picture)
    }

    func screenStopped() {
        for (id, operation) in pending where operation.capture?.intent.screen == true {
            operation.capture?.screen?.stop()
            operation.capture?.screen = nil
            if !committing { cancel(id) }
        }
        presentation.dismissPicker()
        guard let sessionId else { return }
        capture?.screen?.stop(); capture?.screen = nil
        refreshPictures()
        Task { [weak self] in
            guard let self else { return }
            await senderMutations.run { @MainActor in
                guard !self.closed, self.sessionId == sessionId else { return }
                let tracks = self.capture?.tracks ?? [nil, nil, nil]
                for peer in self.peers.values {
                    do {
                        try await peer.replace(tracks: tracks)
                        try await peer.renegotiate()
                    } catch {
                        guard self.sessionId == sessionId else { return }
                        await self.fail(peer, sessionId: sessionId)
                    }
                }
            }
        }
        emit(.screenStopped(sessionId: sessionId))
        publishLocal()
    }
}

extension NativeMediaRuntime {
    func startObservation() {
        guard observation == nil else { return }
        observation = Task { [weak self] in
            while !Task.isCancelled {
                guard let self, !self.closed, sessionId != nil else { return }
                if capture?.microphone != nil, AVCaptureDevice.authorizationStatus(for: .audio) != .authorized {
                    emit(.permissionRevoked(
                        permission: .microphone,
                        source: .operatingSystem
                    )); await closeSession(); return
                }
                if capture?.camera != nil, AVCaptureDevice.authorizationStatus(for: .video) != .authorized {
                    emit(.permissionRevoked(
                        permission: .camera,
                        source: .operatingSystem
                    )); await closeSession(); return
                }
                publishLocal()
                do { try await Task.sleep(for: .milliseconds(500)) } catch { return }
            }
        }
    }

    func publishLocal() {
        guard let sessionId, let capture, !closed else { return }
        let state = capture.state(interrupted: audioInterrupted)
        guard state != lastState else { return }
        lastState = state
        refreshPictures()
        try? presentation.show(pending: false, state: state)
        emit(.localStateChanged(sessionId: sessionId, intentRevision: intentRevision, state: state))
    }

    func stopSession() -> [Data: NativeMediaPeer] {
        audioDevice.stop()
        audioDevice.setMuted(false)
        let peers = peers
        self.peers.removeAll(); sessionId = nil
        peerGenerations.removeAll()
        for operation in pending.values {
            operation.cancelled = true; operation.capture?.stop(except: capture)
        }
        pending.removeAll(); promptOperation = nil
        capture?.stop(); capture = nil
        surfaces.removeAll(); remotePictures.removeAll(); compositor.resetSession()
        presentation.close()
        observation?.cancel(); observation = nil; lastState = nil
        audioHold?.close(); audioHold = nil
        CallAudioSessionManager.shared.releaseMedia(owner: owner)
        if Self.captureOwner == owner { Self.captureOwner = nil }
        return peers
    }

    func closeSession() async {
        let peers = stopSession()
        for peer in peers.values {
            await peer.close()
        }
    }
}
