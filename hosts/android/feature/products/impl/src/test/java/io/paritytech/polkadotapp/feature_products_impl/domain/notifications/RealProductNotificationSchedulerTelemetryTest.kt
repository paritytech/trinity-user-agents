@file:OptIn(ExperimentalTime::class)

package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkConstructor
import io.mockk.mockkStatic
import io.mockk.unmockkAll
import io.paritytech.polkadotapp.common.data.telemetry.HostEvent
import io.paritytech.polkadotapp.common.data.telemetry.HostEventCapture
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOrigin
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOriginProvider
import io.paritytech.polkadotapp.common.data.telemetry.HostMarkerReporter
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.feature_products_impl.data.scheduledNotification.ScheduledProductNotification
import io.paritytech.polkadotapp.feature_products_impl.data.scheduledNotification.ScheduledProductNotificationRepository
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.truapi.ProductId
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

class RealProductNotificationSchedulerTelemetryTest {
    private val alarmManager = mockk<AlarmManager>(relaxed = true)
    private val context = mockk<Context> {
        every { getSystemService(AlarmManager::class.java) } returns alarmManager
    }
    private val repository = mockk<ScheduledProductNotificationRepository>(relaxUnitFun = true)
    private val timeProvider = mockk<TimeProvider>()
    private val originProvider = HostEventOriginProvider {
        HostEventOrigin(
            appVariant = "nightly",
            appFlavor = "gp",
            nativeAppVersion = "1.2.3",
            platform = "android",
            osVersion = "35",
            appBuild = 42,
        )
    }
    private val captured = mutableListOf<HostEvent>()
    private val capture = HostEventCapture { build -> build()?.let { captured += it } }
    private val scheduler = RealProductNotificationScheduler(
        context,
        repository,
        ProductNotificationTelemetry(
            timeProvider,
            originProvider,
            capture,
            HostMarkerReporter(ProductNotificationMarkerTable(), originProvider, capture),
        ),
    )

    private val productId = ProductId.parse("acme.dot").getOrThrow()
    private val otherProductId = ProductId.parse("other.dot").getOrThrow()
    private val scheduledAt = Instant.fromEpochMilliseconds(DUE)

    @Before
    fun setUp() {
        mockkConstructor(Intent::class)
        every { anyConstructed<Intent>().setAction(any()) } returns mockk()
        every { anyConstructed<Intent>().putExtra(any<String>(), any<String>()) } returns mockk()
        every { anyConstructed<Intent>().putExtra(any<String>(), any<Int>()) } returns mockk()
        mockkStatic(PendingIntent::class)
        every { PendingIntent.getBroadcast(any(), any(), any(), any()) } returns mockk()
        coEvery { repository.countAll() } returns 0
        coEvery { repository.exists(any(), any()) } returns false
    }

    @After
    fun tearDown() {
        unmockkAll()
    }

    @Test
    fun `an accepted booking records scheduled with its id and due time`() = runBlocking {
        // When
        val id = scheduler.schedule(productId, title = null, "hello", deeplink = "polkadot://secret", scheduledAt).getOrThrow()

        // Then
        assertEquals(
            listOf(
                event(
                    ProductNotificationStep.SCHEDULED,
                    tags = productTags,
                    extras = baseExtras + mapOf(
                        "product_notification.id" to id.value.toUInt().toLong(),
                        "product_notification.scheduled_at_unix_ms" to DUE,
                    ),
                ),
            ),
            captured,
        )
    }

    @Test
    fun `a full store records the refusal and how many it held`() = runBlocking {
        // Given a store past the cap, so the count cannot be the cap by coincidence
        coEvery { repository.countAll() } returns 70

        // When
        val result = scheduler.schedule(productId, title = null, "hello", deeplink = null, scheduledAt)

        // Then
        assertTrue(result.exceptionOrNull() is ProductPushNotificationException.ScheduleLimitReached)
        assertEquals(
            listOf(
                marker(
                    "limit_reached",
                    HostEventLevel.WARNING,
                    tags = mapOf("product" to "acme.dot"),
                    extras = mapOf("booked" to 70L),
                ),
            ),
            captured,
        )
    }

    @Test
    fun `an id collision records the failure with its step and its id`() = runBlocking {
        // Given
        val ids = mutableListOf<NotificationId>()
        coEvery { repository.exists(productId, capture(ids)) } returns true

        // When
        scheduler.schedule(productId, title = null, "hello", deeplink = null, scheduledAt)

        // Then
        assertEquals(
            listOf(
                notScheduled(
                    "id_collision",
                    ProductPushNotificationException.IdCollision::class.java.name,
                    id = ids.single().value,
                ),
            ),
            captured,
        )
    }

    @Test
    fun `a refused alarm records add_failed with the refusal and returns it as the cause`() = runBlocking {
        // Given
        val refusal = SecurityException("exact alarms are off")
        every { alarmManager.setAndAllowWhileIdle(any(), any(), any()) } throws refusal
        val ids = mutableListOf<NotificationId>()
        coEvery { repository.exists(productId, capture(ids)) } returns false

        // When
        val result = scheduler.schedule(productId, title = null, "hello", deeplink = null, scheduledAt)

        // Then
        assertSame(refusal, result.exceptionOrNull()?.cause)
        assertEquals(
            listOf(notScheduled("add_failed", "java.lang.SecurityException", id = ids.single().value)),
            captured,
        )
    }

    @Test
    fun `a failed insert records store_failed with the error and returns it as the cause`() = runBlocking {
        // Given
        val storeError = IllegalStateException("disk full")
        coEvery { repository.insert(any()) } throws storeError
        val ids = mutableListOf<NotificationId>()
        coEvery { repository.exists(productId, capture(ids)) } returns false

        // When
        val result = scheduler.schedule(productId, title = null, "hello", deeplink = null, scheduledAt)

        // Then
        assertSame(storeError, result.exceptionOrNull()?.cause)
        assertEquals("disk full", result.exceptionOrNull()?.message)
        assertEquals(
            listOf(notScheduled("store_failed", "java.lang.IllegalStateException", id = ids.single().value)),
            captured,
        )
    }

    @Test
    fun `a failed count records read_failed without an id and returns the error as the cause`() = runBlocking {
        // Given
        val readError = IllegalStateException("database closed")
        coEvery { repository.countAll() } throws readError

        // When
        val result = scheduler.schedule(productId, title = null, "hello", deeplink = null, scheduledAt)

        // Then
        assertSame(readError, result.exceptionOrNull()?.cause)
        assertEquals(listOf(notScheduled("read_failed", "java.lang.IllegalStateException", id = null)), captured)
    }

    @Test
    fun `a failed id lookup records read_failed without an id`() = runBlocking {
        // Given
        val readError = IllegalStateException("database closed")
        coEvery { repository.exists(any(), any()) } throws readError

        // When
        val result = scheduler.schedule(productId, title = null, "hello", deeplink = null, scheduledAt)

        // Then
        assertSame(readError, result.exceptionOrNull()?.cause)
        assertEquals(listOf(notScheduled("read_failed", "java.lang.IllegalStateException", id = null)), captured)
    }

    @Test
    fun `a cancelled count records nothing and stays a cancellation`() = runBlocking {
        // Given
        val cancellation = CancellationException("closed")
        coEvery { repository.countAll() } throws cancellation

        // When
        val thrown = runCatching { scheduler.schedule(productId, title = null, "hello", deeplink = null, scheduledAt) }

        // Then
        assertSame(cancellation, thrown.exceptionOrNull())
        assertEquals(emptyList<HostEvent>(), captured)
    }

    @Test
    fun `a cancelled insert records nothing and stays a cancellation`() = runBlocking {
        // Given
        val cancellation = CancellationException("closed")
        coEvery { repository.insert(any()) } throws cancellation

        // When
        val thrown = runCatching { scheduler.schedule(productId, title = null, "hello", deeplink = null, scheduledAt) }

        // Then
        assertSame(cancellation, thrown.exceptionOrNull())
        assertEquals(emptyList<HostEvent>(), captured)
    }

    @Test
    fun `a cancelled cancel records nothing and stays a cancellation`() = runBlocking {
        // Given
        val cancellation = CancellationException("closed")
        coEvery { repository.delete(any(), any()) } throws cancellation

        // When
        val thrown = runCatching { scheduler.cancel(productId, NotificationId(7)) }

        // Then
        assertSame(cancellation, thrown.exceptionOrNull())
        assertEquals(emptyList<HostEvent>(), captured)
    }

    @Test
    fun `a cancelled uninstall records nothing and stays a cancellation`() = runBlocking {
        // Given
        val cancellation = CancellationException("closed")
        coEvery { repository.getAll() } returns listOf(stored(productId, 7))
        coEvery { repository.deleteAllByProduct(productId) } throws cancellation

        // When
        val thrown = runCatching { scheduler.cancelAllForProduct(productId) }

        // Then
        assertSame(cancellation, thrown.exceptionOrNull())
        assertEquals(emptyList<HostEvent>(), captured)
    }

    @Test
    fun `an alarm refused on restore records add_failed with its id`() = runBlocking {
        // Given
        every { alarmManager.setAndAllowWhileIdle(any(), any(), any()) } throws SecurityException("exact alarms are off")
        coEvery { repository.getAll() } returns listOf(stored(productId, 7))

        // When
        val result = scheduler.restoreAll()

        // Then
        assertTrue(result.isSuccess)
        assertEquals(listOf(notScheduled("add_failed", "java.lang.SecurityException", id = 7)), captured)
    }

    @Test
    fun `a cancelled restore records nothing and stays a cancellation`() = runBlocking {
        // Given
        val cancellation = CancellationException("closed")
        coEvery { repository.getAll() } throws cancellation

        // When
        val thrown = runCatching { scheduler.restoreAll() }

        // Then
        assertSame(cancellation, thrown.exceptionOrNull())
        assertEquals(emptyList<HostEvent>(), captured)
    }

    @Test
    fun `cancel of a stored booking records cancelled`() = runBlocking {
        // Given
        coEvery { repository.delete(productId, any()) } returns true

        // When
        scheduler.cancel(productId, NotificationId(7))

        // Then
        assertEquals(listOf(cancelled(productTags, id = 7)), captured)
    }

    @Test
    fun `cancel of an unknown id records nothing`() = runBlocking {
        // Given
        coEvery { repository.delete(productId, any()) } returns false

        // When
        scheduler.cancel(productId, NotificationId(7))

        // Then
        assertEquals(emptyList<HostEvent>(), captured)
    }

    @Test
    fun `a cancel whose delete fails records nothing`() = runBlocking {
        // Given
        coEvery { repository.delete(any(), any()) } throws IllegalStateException("disk full")

        // When
        val result = scheduler.cancel(productId, NotificationId(7))

        // Then
        assertTrue(result.isFailure)
        assertEquals(emptyList<HostEvent>(), captured)
    }

    @Test
    fun `uninstall records one cancelled per stored row of that product`() = runBlocking {
        // Given
        coEvery { repository.getAll() } returns listOf(
            stored(productId, 7),
            stored(otherProductId, 8),
            stored(productId, 9),
        )

        // When
        scheduler.cancelAllForProduct(productId)

        // Then
        assertEquals(listOf(cancelled(productTags, id = 7), cancelled(productTags, id = 9)), captured)
    }

    private fun stored(product: ProductId, id: Int) = ScheduledProductNotification(
        productId = product,
        notificationId = NotificationId(id),
        title = null,
        text = "hello",
        deeplink = null,
        scheduledAt = scheduledAt,
    )

    private fun notScheduled(reason: String, errorType: String, id: Int?) = marker(
        "not_scheduled",
        HostEventLevel.ERROR,
        tags = mapOf("product" to "acme.dot", "reason" to reason, "error_type" to errorType),
        extras = buildMap { id?.let { put("notification_id", it.toUInt().toLong()) } },
    )

    private fun marker(
        name: String,
        level: HostEventLevel,
        tags: Map<String, String>,
        extras: Map<String, Any> = emptyMap(),
    ) = HostEvent(
        name = "truapi.product_notification.$name",
        level = level,
        tags = originTags + tags,
        extras = baseExtras + extras,
    )

    private fun cancelled(tags: Map<String, String>, id: Int) = event(
        ProductNotificationStep.CANCELLED,
        tags,
        baseExtras + ("product_notification.id" to id.toUInt().toLong()),
    )

    private fun event(step: ProductNotificationStep, tags: Map<String, String>, extras: Map<String, Any>) =
        HostEvent(name = step.eventName, tags = tags, extras = extras, level = HostEventLevel.INFO)

    private companion object {
        const val DUE = 2_000_000_000_000L

        val originTags = mapOf(
            "host.platform" to "android",
            "host.app_variant" to "nightly",
            "host.app_flavor" to "gp",
            "host.native_app_version" to "1.2.3",
            "host.os_version" to "35",
        )
        val productTags = mapOf(
            "host.platform" to "android",
            "host.app_variant" to "nightly",
            "host.app_flavor" to "gp",
            "host.native_app_version" to "1.2.3",
            "product_notification.product_id" to "acme.dot",
        )
        val baseExtras = mapOf<String, Any>("host.app_build" to 42L)
    }
}
