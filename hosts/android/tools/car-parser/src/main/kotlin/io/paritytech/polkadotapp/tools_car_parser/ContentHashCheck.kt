package io.paritytech.polkadotapp.tools_car_parser

import io.ipfs.multihash.Multihash
import io.paritytech.polkadotapp.tools_ipfs_api.Cid
import org.bouncycastle.crypto.Digest
import org.bouncycastle.crypto.digests.Blake2bDigest
import org.bouncycastle.crypto.digests.SHA256Digest
import java.io.InputStream

/**
 * Reads this stream to its end and throws unless its bytes hash to the digest [cid] names. Only sha2-256, which
 * IPFS gateways address blocks by, and blake2b-256, which Bulletin does, can be checked; any other hash is refused.
 */
internal fun InputStream.requireHashesTo(cid: Cid) {
    val digest = digestFor(cid)
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    while (true) {
        val read = read(buffer)
        if (read < 0) break
        digest.update(buffer, 0, read)
    }

    val hash = ByteArray(digest.digestSize).also { digest.doFinal(it, 0) }
    require(hash.contentEquals(cid.hash)) { "Content does not hash to its CID $cid" }
}

private fun digestFor(cid: Cid): Digest = when (cid.type) {
    Multihash.Type.sha2_256 -> SHA256Digest()
    Multihash.Type.blake2b_256 -> Blake2bDigest(256)
    else -> throw IllegalArgumentException("Cannot check content addressed by ${cid.type}: $cid")
}
