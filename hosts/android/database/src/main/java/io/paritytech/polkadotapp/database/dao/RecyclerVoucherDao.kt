package io.paritytech.polkadotapp.database.dao

import androidx.room.Dao
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.Query
import androidx.room.Transaction
import io.paritytech.polkadotapp.database.model.RecyclerVoucherLocal
import kotlinx.coroutines.flow.Flow

private const val VOUCHERS_IN_RECYCLER_QUERY = "SELECT * FROM recycler_vouchers WHERE locationRecyclerIndex IS NOT NULL"
private const val ALL_VOUCHERS_QUERY = "SELECT * FROM recycler_vouchers"

@Dao
interface RecyclerVoucherDao {
    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(voucher: RecyclerVoucherLocal)

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertAll(vouchers: List<RecyclerVoucherLocal>)

    // A freshly allocated key must never land on an existing row: that row's key may already be handed off.
    @Insert(onConflict = OnConflictStrategy.ABORT)
    suspend fun insertNew(vouchers: List<RecyclerVoucherLocal>)

    @Query("SELECT * FROM recycler_vouchers")
    fun subscribeAll(): Flow<List<RecyclerVoucherLocal>>

    /**
     * The location always; the fungibilities only when they could be worked out.
     *
     * A null *parameter* leaves the stored fungibility standing, as [CoinDao.updateCoinPresence] treats a null age.
     *
     * A null *column* is what "the maximum has never been frozen" looks like, so the maximum is written
     * exactly once: on the voucher's first landing in a ring, the only moment all three parts of its
     * recycler key first exist at once. Everything after that keeps the historical value, zero included —
     * a ring already drained when the voucher arrived really does have a maximum of zero, and the
     * `current > max` state the view absorbs depends on that value never moving.
     */
    @Query(
        """
        UPDATE recycler_vouchers
        SET locationRecyclerIndex = :recyclerIndex,
            recyclerMembers = :recyclerMembers,
            enteredAt = CASE WHEN locationRecyclerIndex = :recyclerIndex
                THEN COALESCE(enteredAt, :enteredAt) ELSE :enteredAt END,
            recyclerFungibility = COALESCE(:recyclerFungibility, recyclerFungibility),
            maxRecyclerFungibility = CASE
                WHEN :maxRecyclerFungibility IS NULL THEN maxRecyclerFungibility
                WHEN maxRecyclerFungibility IS NULL THEN :maxRecyclerFungibility
                ELSE maxRecyclerFungibility
            END,
            recyclerUnloaded = :recyclerUnloaded
        WHERE ringVrfPublicKey = :ringVrfPublicKey
        """
    )
    suspend fun updateLocation(
        ringVrfPublicKey: ByteArray,
        recyclerIndex: Int,
        recyclerMembers: Int,
        enteredAt: Long?,
        recyclerFungibility: Int?,
        maxRecyclerFungibility: Int?,
        recyclerUnloaded: Int?
    )

    @Transaction
    suspend fun updateLocations(updates: List<RecyclerVoucherLocationUpdate>) {
        updates.forEach { update ->
            updateLocation(
                ringVrfPublicKey = update.ringVrfPublicKey,
                recyclerIndex = update.recyclerIndex,
                recyclerMembers = update.recyclerMembers,
                enteredAt = update.enteredAt,
                recyclerFungibility = update.recyclerFungibility,
                maxRecyclerFungibility = update.maxRecyclerFungibility,
                recyclerUnloaded = update.recyclerUnloaded
            )
        }
    }

    @Query("UPDATE recycler_vouchers SET aliasUnloaded = :aliasUnloaded WHERE ringVrfPublicKey = :ringVrfPublicKey")
    suspend fun updateAliasUnloaded(ringVrfPublicKey: ByteArray, aliasUnloaded: Boolean)

    @Transaction
    suspend fun updateAliasUnloadedStates(updates: List<RecyclerVoucherAliasUpdate>) {
        updates.forEach { update ->
            updateAliasUnloaded(ringVrfPublicKey = update.ringVrfPublicKey, aliasUnloaded = update.aliasUnloaded)
        }
    }

    @Query("SELECT * FROM recycler_vouchers WHERE installationId = :installationId AND ringVrfKeyIndex IN (:indices)")
    suspend fun getByRingVrfKeyIndices(installationId: ByteArray, indices: List<Int>): List<RecyclerVoucherLocal>

    @Query("SELECT MAX(ringVrfKeyIndex) FROM recycler_vouchers WHERE installationId = :installationId")
    suspend fun getMaxRingVrfKeyIndex(installationId: ByteArray): Int?

    @Query(VOUCHERS_IN_RECYCLER_QUERY)
    suspend fun getVouchersInRecycler(): List<RecyclerVoucherLocal>

    @Query(VOUCHERS_IN_RECYCLER_QUERY)
    fun subscribeVouchersInRecycler(): Flow<List<RecyclerVoucherLocal>>

    @Query(ALL_VOUCHERS_QUERY)
    suspend fun getAllVouchers(): List<RecyclerVoucherLocal>

    @Query(ALL_VOUCHERS_QUERY)
    fun subscribeAllVouchers(): Flow<List<RecyclerVoucherLocal>>
}

class RecyclerVoucherLocationUpdate(
    val ringVrfPublicKey: ByteArray,
    val recyclerIndex: Int,
    val recyclerMembers: Int,
    val enteredAt: Long?,
    /** Null leaves the stored fungibility standing — see [RecyclerVoucherDao.updateLocation]. */
    val recyclerFungibility: Int?,
    val maxRecyclerFungibility: Int?,
    /** Null clears the stored count, so no deadline is ever computed from a stale one. */
    val recyclerUnloaded: Int?
)

class RecyclerVoucherAliasUpdate(
    val ringVrfPublicKey: ByteArray,
    val aliasUnloaded: Boolean,
)
