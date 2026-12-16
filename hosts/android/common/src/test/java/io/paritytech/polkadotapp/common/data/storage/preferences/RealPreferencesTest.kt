package io.paritytech.polkadotapp.common.data.storage.preferences

import android.content.Context
import android.content.SharedPreferences
import android.content.pm.ApplicationInfo
import io.mockk.every
import io.mockk.mockk
import org.junit.Assert.assertEquals
import org.junit.Test

class RealPreferencesTest {
    private val disk = FakeSharedPreferences()
    private val context = mockk<Context> {
        every { getSharedPreferences(any(), any()) } returns disk.preferences
        every { applicationInfo } returns ApplicationInfo().apply { dataDir = "/data" }
    }
    private val preferences = RealPreferences(context)

    // A field whose reads fail after one bad write can never be written again by a caller that reads it first.
    @Test
    fun `a write that does not reach the disk reports it and keeps the previous value`() {
        preferences.putStringNow(FIELD, "before")

        disk.full = true
        val written = preferences.putStringNow(FIELD, "after")

        assertEquals(false to "before", written to preferences.getString(FIELD))
    }

    @Test
    fun `a removal that does not reach the disk reports it and keeps the previous value`() {
        preferences.putStringNow(FIELD, "before")

        disk.full = true
        val removed = preferences.removeStringNow(FIELD)

        assertEquals(false to "before", removed to preferences.getString(FIELD))
    }

    @Test
    fun `a first write that does not reach the disk leaves the field absent`() {
        disk.full = true
        preferences.putStringNow(FIELD, "after")

        assertEquals(false, preferences.contains(FIELD))
    }

    @Test
    fun `the next write goes through once the disk has room`() {
        disk.full = true
        preferences.putStringNow(FIELD, "lost")
        disk.full = false

        val written = preferences.putStringNow(FIELD, "after")

        assertEquals(true to "after", written to preferences.getString(FIELD))
    }

    private companion object {
        const val FIELD = "field"
    }
}

/** Changes the value in memory even when `commit` fails, as Android does. */
private class FakeSharedPreferences {
    var full = false
    private val memory = mutableMapOf<String, String>()

    val preferences = mockk<SharedPreferences> {
        every { contains(any()) } answers { firstArg() in memory }
        every { getString(any(), any()) } answers { memory[firstArg()] ?: secondArg() }
        every { edit() } answers { editor() }
    }

    private fun editor(): SharedPreferences.Editor {
        val changes = mutableMapOf<String, String?>()
        fun applyChanges() = changes.forEach { (field, value) ->
            if (value == null) memory.remove(field) else memory[field] = value
        }
        return mockk {
            every { putString(any(), any()) } answers { changes[firstArg()] = secondArg(); this@mockk }
            every { remove(any()) } answers { changes[firstArg()] = null; this@mockk }
            every { commit() } answers { applyChanges(); !full }
            every { apply() } answers { applyChanges() }
        }
    }
}
