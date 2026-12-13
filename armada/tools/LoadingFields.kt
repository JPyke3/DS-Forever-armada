package com.jrees.wowcompanion

import java.awt.image.BufferedImage
import java.io.ByteArrayOutputStream
import java.io.DataOutputStream
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardCopyOption
import java.nio.file.attribute.PosixFilePermissions
import java.time.LocalDateTime
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import javax.imageio.ImageIO
import kotlin.math.ceil
import kotlin.math.min

/* Run from the Respec repository root with a JVM Kotlin compiler and the upstream checkout alongside it.
 *
 * kotlinc ../upstream-ds-forever/companion/app/src/main/java/com/jrees/wowcompanion/LoadingMath.kt \
 *   armada/tools/LoadingFields.kt -include-runtime -d /tmp/armada-loading-fields.jar
 * java -Djava.awt.headless=true -jar /tmp/armada-loading-fields.jar armada/art
 */
fun main(args: Array<String>) {
    val art = Path.of(args.single())
    val image: BufferedImage = ImageIO.read(art.resolve("home_swirl.png").toFile())
    require(image.width == image.height)
    val lum = FloatArray(image.width * image.height) { i ->
        val rgb = image.getRGB(i % image.width, i / image.width)
        maxOf(rgb shr 16 and 255, rgb shr 8 and 255, rgb and 255) / 255f
    }
    val math = LoadingMath
    val maps = math.maps(lum, image.width)
    val size = math.M * math.M
    val interval = 0.033f
    val arrival = FloatArray(size) { math.arrive(maps.near[it]) }
    val armArrival = FloatArray(size) { math.arrive(maps.pos[it]) }
    val endLight = ceil((math.JOURNEY + math.HOLD + math.FADE * 0.5f) / interval).toInt()
    val endTail = ((math.JOURNEY + math.TAIL) / interval).toInt()

    val permissions = PosixFilePermissions.asFileAttribute(PosixFilePermissions.fromString("rw-r--r--"))
    val temporary = Files.createTempFile(art, "loading-", ".zip", permissions)
    try {
        ZipOutputStream(Files.newOutputStream(temporary)).use { zip ->
            zip.setLevel(9)
            fun entry(name: String, bytes: ByteArray) {
                val record = ZipEntry(name)
                record.setTimeLocal(LocalDateTime.of(1980, 2, 1, 0, 0))
                zip.putNextEntry(record)
                zip.write(bytes)
                zip.closeEntry()
            }
            val head = ByteArrayOutputStream()
            DataOutputStream(head).use { data ->
                data.writeInt(math.M)
                data.writeInt(endLight)
                data.writeInt(endTail)
                for (position in maps.head) data.writeFloat(position)
            }
            entry("head", head.toByteArray())

            // Each record is a Cairo A8 mask in the same swirl coordinates as the head.
            val pixels = ByteArray(size)
            for (frame in 0..endLight) {
                val elapsed = frame * interval
                for (i in pixels.indices) {
                    val age = elapsed - arrival[i]
                    val light = math.life(age, stays = true) * math.band(maps.dist[i], maps.near[i], age)
                    pixels[i] = (light * 255f).toInt().toByte()
                }
                entry("light/$frame", pixels)
            }
            for (frame in 0..endTail) {
                val elapsed = frame * interval
                for (i in pixels.indices) {
                    val age = elapsed - armArrival[i]
                    val decay = if (maps.pos[i] < 2f && age in 0f..math.TAIL) 1f - age / math.TAIL else 0f
                    val alpha = min(1f, maps.arm[i] * 1.4f) * decay * decay
                    pixels[i] = (alpha * 255f).toInt().toByte()
                }
                entry("tail/$frame", pixels)
            }
        }
        Files.move(temporary, art.resolve("loading_fields.zip"), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
    } finally {
        Files.deleteIfExists(temporary)
    }
}
