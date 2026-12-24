package io.paritytech.polkadotapp.feature_chats_impl.domain.chatRequest

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkStatic
import io.mockk.unmockkStatic
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.CurrentTimeContext
import io.paritytech.polkadotapp.common.domain.model.X25519PublicKey
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_account_api.domain.model.SharedSecretDerivationDomain
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Contact
import io.paritytech.polkadotapp.feature_chats_impl.data.chatRequest.signerAccountId
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRequestRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactsRepository
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.RequestContentV1
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.VersionedRequestContent
import io.paritytech.polkadotapp.feature_statement_store_api.data.models.StatementProofRemote
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import kotlin.time.Instant

class IncomingChatRequestReplayTest {
    private val peer: AccountId = ByteArray(32) { 7 }.intoAccountId()
    private val domain = SharedSecretDerivationDomain("test")

    private val requests = mutableMapOf<String, ChatRequest>()
    private val contacts = mutableMapOf<AccountId, Contact>()

    private val chatRequestRepository: ChatRequestRepository = mockk(relaxed = true) {
        coEvery { getById(any()) } answers { requests[firstArg()] }
        coEvery { save(any()) } answers { firstArg<ChatRequest>().let { requests[it.id] = it } }
        coEvery { delete(any()) } answers { requests.remove(firstArg<String>()) }
        coEvery { updateStatus(any(), any()) } answers {
            val id = firstArg<String>()
            requests[id] = requests.getValue(id).copy(status = secondArg())
        }
    }

    private val contactsRepository: ContactsRepository = mockk(relaxed = true) {
        coEvery { getContact(any()) } answers { contacts[firstArg()] }
        coEvery { saveContact(any()) } answers { firstArg<Contact>().let { contacts[it.accountId] = it } }
        coEvery { updateChatRequestId(any(), any()) } answers {
            val id = firstArg<AccountId>()
            contacts[id] = contacts.getValue(id).copy(pendingChatRequestId = secondArg())
        }
        coEvery { markChatRequestAccepted(any(), any()) } answers {
            val id = firstArg<AccountId>()
            contacts[id] = contacts.getValue(id).copy(pendingChatRequestId = null, establishedAt = secondArg())
        }
        coEvery { withTransaction(any<suspend () -> Any?>()) } coAnswers { firstArg<suspend () -> Any?>().invoke() }
    }

    private val verifier: IncomingChatRequestVerifier = mockk {
        coEvery { verify(any()) } returns Result.success(Unit)
    }

    private val processor = RealIncomingChatRequestProcessor(
        contactsRepository = contactsRepository,
        chatRequestRepository = chatRequestRepository,
        chatRoomRepository = mockk(relaxed = true),
        getChatPeerContactDataUseCase = mockk(),
        verifier = verifier,
        accountRepository = mockk(relaxed = true),
        ourDeviceKeypairProvider = mockk(relaxed = true),
        chatEngine = { mockk(relaxed = true) },
        currentTimeContext = CurrentTimeContext { Instant.fromEpochMilliseconds(5_000) },
        chatAcceptanceRepository = mockk(relaxed = true),
        deleteRoomUseCase = mockk(relaxed = true),
        contactDevicesRepository = mockk(relaxed = true),
    )

    @Before
    fun setUp() {
        mockkStatic("io.paritytech.polkadotapp.feature_chats_impl.data.chatRequest.ChatRequestProverKt")
        every { any<StatementProofRemote>().signerAccountId() } returns peer
    }

    @After
    fun tearDown() {
        unmockkStatic("io.paritytech.polkadotapp.feature_chats_impl.data.chatRequest.ChatRequestProverKt")
    }

    @Test
    fun `a newer request replaces the pending one, which is kept as cancelled`() = runBlocking {
        givenPendingRequest("older", timestamp = 1_000)

        val result = processor.processIncomingRequest(data(request("newer", timestamp = 2_000))).getOrThrow()

        assertEquals(IncomingRequestProcessingResult.RequestUpdated::class, result::class)
        assertEquals("newer", contacts.getValue(peer).pendingChatRequestId)
        assertEquals(ChatRequest.Status.CANCELLED, requests.getValue("older").status)
        assertEquals(ChatRequest.Status.PENDING, requests.getValue("newer").status)
    }

    @Test
    fun `an older request arriving after a newer one is kept as cancelled`() = runBlocking {
        givenPendingRequest("newer", timestamp = 2_000)

        val result = processor.processIncomingRequest(data(request("older", timestamp = 1_000))).getOrThrow()

        assertEquals(IncomingRequestProcessingResult.Ignored.ChatRequestAlreadyProcessed, result)
        assertEquals("newer", contacts.getValue(peer).pendingChatRequestId)
        assertEquals(ChatRequest.Status.CANCELLED, requests.getValue("older").status)
    }

    @Test
    fun `an older request replayed after the newer one was accepted is not accepted again`() = runBlocking {
        givenPendingRequest("older", timestamp = 1_000)

        processor.processIncomingRequest(data(request("newer", timestamp = 2_000))).getOrThrow()
        processor.acceptIncomingRequest(contacts.getValue(peer)).getOrThrow()

        val replay = processor.processIncomingRequest(data(request("older", timestamp = 1_000))).getOrThrow()

        assertEquals(IncomingRequestProcessingResult.Ignored.RequestAlreadyCancelled, replay)
        assertEquals(null, contacts.getValue(peer).pendingChatRequestId)
        assertEquals(ChatRequest.Status.ACCEPTED, requests.getValue("newer").status)
    }

    private fun givenPendingRequest(id: String, timestamp: Long) {
        contacts[peer] = Contact(
            accountId = peer,
            username = "peer",
            chatKey = X25519PublicKey.fromBytes(ByteArray(32).toDataByteArray()).getOrThrow(),
            ourMetaAccountId = 1,
            avatarUrl = null,
            sharedSecretDerivationDomain = domain,
            pendingChatRequestId = id,
            addedAt = Instant.fromEpochMilliseconds(timestamp),
        )
        requests[id] = ChatRequest(
            welcomeMessageId = id,
            peer = peer,
            timestamp = timestamp,
            direction = ChatRequest.Direction.INCOMING,
            status = ChatRequest.Status.PENDING,
            delivery = ChatRequest.Delivery.DeliveredUntracked,
            encodedContent = null,
        )
    }

    private fun request(id: String, timestamp: Long) = IncomingChatRequestStatement.Request(
        requestId = id,
        timestamp = timestamp,
        proof = mockk<StatementProofRemote>(),
        content = VersionedRequestContent.V1(RequestContentV1(pushToken = null, welcomeMessage = null)),
    )

    private fun data(request: IncomingChatRequestStatement.Request) = IncomingChatRequestData(request, 1, domain)
}
