package dev.basa.android.folders

import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt

/** A drawn cover: a scene, an ink and a seed describe it completely, so every device shows the same picture. */
internal enum class FolderScene(val id: String) {
    Ridge("ridge"),
    Shore("shore"),
    Orbit("orbit"),
    Skyline("skyline"),
    Meadow("meadow"),
    Contour("contour"),
    Weave("weave"),
}

internal enum class FolderInk(val id: String) {
    Pixel("pixel"),
    Character("text"),
}

/** Matches the tone order of the desktop scenes. */
internal enum class FolderTone { Dust, Far, Middle, Near, Light }

internal data class FolderCell(val level: Int, val tone: FolderTone)

internal data class FolderArt(val scene: FolderScene, val ink: FolderInk, val seed: UInt) {
    fun encode(): String {
        val hex = seed.toString(16).padStart(8, '0')
        return "${scene.id}_${ink.id}_$hex"
    }

    /** The scene entry in a folder layout, without the `cover_` prefix. */
    fun layoutEntry(): String = "cover_${encode()}"

    companion object {
        private val scenes = FolderScene.entries

        fun automatic(folderId: String): FolderArt {
            val seed = folderHash(folderId)
            return FolderArt(scenes[((mix(seed) % scenes.size.toUInt()).toInt())], FolderInk.Pixel, seed)
        }

        /** Reads `cover_<scene>_<ink>_<8 hex digits>` as stored in the folder layout. */
        fun parseLayoutEntry(entry: String): FolderArt? {
            if (!entry.startsWith("cover_")) return null
            return parse(entry.removePrefix("cover_"))
        }

        /** Reads `<scene>_<ink>_<8 hex digits>`. */
        fun parse(text: String): FolderArt? {
            val parts = text.split("_")
            if (parts.size != 3) return null
            val scene = scenes.firstOrNull { it.id == parts[0] } ?: return null
            val ink = FolderInk.entries.firstOrNull { it.id == parts[1] } ?: return null
            if (parts[2].isEmpty()) return null
            val seed = parts[2].toUIntOrNull(16) ?: return null
            return FolderArt(scene, ink, seed)
        }

        /** One offer per scene: `mix((seed + batch) * 31 + sceneIndex)` wrapping. */
        fun choices(ink: FolderInk, seed: UInt, batch: UInt): List<FolderArt> {
            val base = seed + batch
            return scenes.mapIndexed { index, scene ->
                FolderArt(scene, ink, mix(base * 31u + index.toUInt()))
            }
        }

        /** Batch zero restores the opened or automatic seed in its own scene. */
        fun offers(folderId: String, ink: FolderInk, batch: UInt, opened: FolderArt?): List<FolderArt> {
            val automatic = automatic(folderId)
            val list = choices(ink, automatic.seed, batch).toMutableList()
            if (batch == 0u) {
                val first = opened ?: automatic
                list[first.scene.ordinal] = FolderArt(first.scene, ink, first.seed)
            }
            return list
        }
    }
}

internal fun folderHash(id: String): UInt {
    var hash = 2_166_136_261u
    for (byte in id.toByteArray(Charsets.UTF_8)) {
        hash = (hash xor (byte.toInt() and 0xFF).toUInt()) * 16_777_619u
    }
    return hash
}

internal fun folderPaletteIndex(id: String): Int = (folderHash(id) % 6u).toInt()

internal fun mix(value: UInt): UInt {
    var x = value
    x = (x xor (x shr 16)) * 0x45d9f3b5u
    x = (x xor (x shr 15)) * 0x2c1b3c6du
    return x xor (x shr 16)
}

private fun unit(x: UInt): Float = (x shr 8).toFloat() / 16_777_216f

private val ditherTile = intArrayOf(0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5)

private fun threshold(col: Int, row: Int): Float = (ditherTile[row % 4 * 4 + col % 4] + 0.5f) / 16f

private fun smooth(value: Float): Float {
    val v = min(1f, max(0f, value))
    return v * v * (3f - 2f * v)
}

/** The remainder that is never negative. */
private fun wrap(value: Float, size: Float): Float {
    val rest = value % size
    return if (rest < 0f) rest + size else rest
}

private fun rounded(value: Float): Float = if (value >= 0f) floor(value + 0.5f) else ceil(value - 0.5f)

private fun hypotF(x: Float, y: Float): Float = hypot(x, y)

/**
 * The cells of a picture, row by row. One byte per cell: level 0..7 in bits 3..5, tone in bits 0..2.
 */
internal fun coverCells(art: FolderArt, cols: Int, rows: Int): ByteArray {
    val picture = FolderPicture(art, cols.toFloat(), rows.toFloat())
    val packed = ByteArray(cols * rows)
    for (row in 0 until rows) {
        for (col in 0 until cols) {
            val drawn = picture.at(col.toFloat(), row.toFloat())
            val shade = drawn.shade * picture.edge(col.toFloat())
            val level = when (art.ink) {
                FolderInk.Pixel -> if (shade > threshold(col, row)) 7 else 0
                FolderInk.Character -> min(6, max(0, (shade * 6.6f).toInt()))
            }
            packed[row * cols + col] = ((level shl 3) or drawn.tone.ordinal).toByte()
        }
    }
    return packed
}

internal fun cellLevel(packed: Byte): Int = (packed.toInt() ushr 3) and 7

internal fun cellTone(packed: Byte): FolderTone = FolderTone.entries[packed.toInt() and 7]

private data class Drawn(val shade: Float, val tone: FolderTone)

private val EmptyCell = Drawn(0f, FolderTone.Dust)

/** Computes the cells of one picture. The geometry is a direct port of the desktop's seven scenes. */
private class FolderPicture(art: FolderArt, width: Float, height: Float) {
    private val scene = art.scene
    private val seed = art.seed
    private val w = width
    private val h = height
    private val dice: FloatArray = arrayOf(1u, 2u, 3u, 4u).map { unit(mix(art.seed xor mix(it))) }.toFloatArray()

    /** The picture dissolves at its left and right ends. */
    fun edge(x: Float): Float = smooth(min(x + 1f, w - x) / (w * 0.14f))

    fun at(x: Float, y: Float): Drawn = when (scene) {
        FolderScene.Ridge -> ridge(x, y)
        FolderScene.Shore -> shore(x, y)
        FolderScene.Orbit -> orbit(x, y)
        FolderScene.Skyline -> skyline(x, y)
        FolderScene.Meadow -> meadow(x, y)
        FolderScene.Contour -> contour(x, y)
        FolderScene.Weave -> weave(x, y)
    }

    /** A fixed random number for a pair of whole numbers. */
    private fun chance(a: Float, b: Float): Float {
        val ai = a.toInt().toUInt() * 0x9e3779b1u
        val bi = b.toInt().toUInt() * 0x85ebca77u
        val turned = (bi shl 13) or (bi shr 19)
        return unit(mix(seed xor mix(ai xor turned)))
    }

    private fun lerp(a: Float, b: Float, t: Float): Float = a + (b - a) * t

    /** Smooth noise from 0 to 1. */
    private fun noise(x: Float, y: Float): Float {
        val i = floor(x)
        val j = floor(y)
        val u = smooth(x - i)
        val v = smooth(y - j)
        val above = lerp(chance(i, j), chance(i + 1f, j), u)
        val below = lerp(chance(i, j + 1f), chance(i + 1f, j + 1f), u)
        return lerp(above, below, v)
    }

    /** Noise along a line with sharp summits, from 0 to 1. */
    private fun peaks(x: Float, row: Float): Float {
        val i = floor(x)
        val summit = 0.3f + chance(i, row + 3f) * 0.4f
        val high = 0.45f + chance(i, row + 4f) * 0.55f
        val at = x - i
        return if (at < summit) {
            val from = chance(i, row + 5f) * 0.4f
            from + (high - from) * at / summit
        } else {
            val to = chance(i + 1f, row + 5f) * 0.4f
            high + (to - high) * (at - summit) / (1f - summit)
        }
    }

    private fun sky(x: Float, y: Float): Drawn =
        if (chance(x, y + 900f) > 0.985f) Drawn(0.45f, FolderTone.Dust) else EmptyCell

    /** Distance to a point, in radii of `r`. */
    private fun distance(x: Float, y: Float, cx: Float, cy: Float, r: Float): Float =
        hypotF(x + 0.5f - cx, y + 0.5f - cy) / r

    private fun ridge(x: Float, y: Float): Drawn {
        val ranges = arrayOf(2f to FolderTone.Near, 1f to FolderTone.Middle, 0f to FolderTone.Far)
        for ((layer, tone) in ranges) {
            val step = h * (1.45f - layer * 0.2f)
            val broad = peaks(x / step + dice[1] * 9f, layer * 40f) * 0.8f
            val fine = peaks(x / step * 3.1f, layer * 40f + 9f) * 0.2f
            val rise = broad + fine
            val base = h * (0.02f + layer * 0.24f)
            val top = base + (1f - rise) * h * (0.78f - layer * 0.12f)
            if (y >= top) {
                val depth = (y - top) / h
                return Drawn(0.95f - depth * (0.9f - layer * 0.35f), tone)
            }
        }
        if (distance(x, y, w * (0.3f + dice[0] * 0.45f), h * 0.36f, h * 0.25f) < 1f) {
            return Drawn(1f, FolderTone.Light)
        }
        return sky(x, y)
    }

    private fun shore(x: Float, y: Float): Drawn {
        val horizon = rounded(h * 0.56f)
        val cx = w * (0.3f + dice[0] * 0.4f)
        if (y < horizon) {
            if (y == horizon - 1f) return EmptyCell
            val rise = horizon - h * (0.06f + dice[1] * 0.14f)
            if (distance(x, y, cx, rise, h * 0.32f) < 1f) return Drawn(1f, FolderTone.Light)
            val cloud = noise(x / (h * 0.9f), floor(y / 2f) * 3.1f)
            return if (y > h * 0.08f && cloud > 0.74f) Drawn(0.5f, FolderTone.Far) else EmptyCell
        }
        val down = (y - horizon) / (h - horizon)
        val long = 2.5f + down * h * 0.55f
        val wave = noise(x / long + y * 7.7f, y * 1.3f)
        val spread = h * (0.24f - down * 0.14f)
        val reach = spread * (0.5f + chance(y, 60f) * 0.8f)
        val sway = (chance(y, 61f) - 0.5f) * h * 0.3f * down
        val off = abs(x + 0.5f - cx - sway)
        if ((y - horizon) % 2f == 1f && off < reach) return Drawn(1f, FolderTone.Light)
        val tone = when {
            down < 0.3f -> FolderTone.Far
            down < 0.65f -> FolderTone.Middle
            else -> FolderTone.Near
        }
        return Drawn(if (wave > 0.42f) 0.95f else 0.3f, tone)
    }

    private fun orbit(x: Float, y: Float): Drawn {
        val cx = w * (0.34f + dice[0] * 0.32f)
        val cy = h * 0.52f
        val r = h * (0.3f + dice[1] * 0.08f)
        val dx = (x + 0.5f - cx) / r
        val dy = (y + 0.5f - cy) / r
        val tilt = 0.18f + dice[2] * 0.2f
        val rx = dx + dy * tilt
        val ry = dy - dx * tilt
        val ring = hypotF(rx, ry * 4.2f)
        val distance = hypotF(dx, dy)
        if (ring >= 1.55f && ring < 2.15f && (ry > 0f || distance > 1f)) {
            return Drawn(if (ring > 1.78f && ring < 1.88f) 0f else 0.9f, FolderTone.Light)
        }
        if (distance < 1f) {
            val up = sqrt(1f - distance * distance)
            val facing = -dx * 0.55f - dy * 0.5f + up * 0.62f
            val lit = min(1f, max(0f, facing))
            val band = noise(dx * 0.7f + 3f, (dy - dx * tilt) * 4.5f) * 0.35f
            return if (lit > 0.62f) Drawn(0.78f + band, FolderTone.Near) else Drawn(0.5f + lit * 0.6f + band * 0.5f, FolderTone.Middle)
        }
        val side = if (dice[0] < 0.5f) 1f else -1f
        val moonX = cx + side * h * 1.35f
        val moonY = h * (0.2f + dice[3] * 0.2f)
        if (distance(x, y, moonX, moonY, h * 0.09f) < 1f) return Drawn(1f, FolderTone.Far)
        return if (chance(x, y + 900f) > 0.975f) Drawn(0.55f, FolderTone.Dust) else EmptyCell
    }

    private fun skyline(x: Float, y: Float): Drawn {
        val streets = arrayOf(1f to FolderTone.Near, 0f to FolderTone.Far)
        for ((layer, tone) in streets) {
            val plot = rounded(max(5f, h * (0.34f - layer * 0.04f)))
            val middle = floor(plot / 2f)
            val shifted = x + layer * middle + rounded(dice[1] * 9f)
            val lot = floor(shifted / plot)
            val inside = wrap(shifted, plot)
            val tall = chance(lot, 70f + layer)
            val share = 0.16f + layer * 0.3f + (1f - tall) * 0.4f
            val top = rounded(h * share)
            val gap = inside == 0f && chance(lot, 80f + layer) > 0.3f
            if (tall > 0.78f && inside == middle && y >= top - h * 0.12f && y < top) {
                return Drawn(1f, tone)
            }
            if (y < top || gap) continue
            val col = inside % 2f
            val row = (y - top) % 3f
            if (layer == 1f && col == 0f && row == 1f && inside < plot - 1f) {
                return if (chance(x, y) > 0.56f) Drawn(1f, FolderTone.Light) else EmptyCell
            }
            return Drawn(if (layer == 1f) 1f else 0.7f, tone)
        }
        val moonX = w * (0.25f + dice[0] * 0.5f)
        val moonY = h * 0.22f
        val r = h * 0.14f
        if (distance(x, y, moonX, moonY, r) < 1f &&
            distance(x, y, moonX + r * 0.6f, moonY - r * 0.3f, r) >= 1f
        ) {
            return Drawn(1f, FolderTone.Light)
        }
        return sky(x, y)
    }

    private fun meadow(x: Float, y: Float): Drawn {
        val plot = rounded(max(6f, h * 0.42f))
        val neighbours = floatArrayOf(0f, 1f, -1f)
        for (near in neighbours) {
            val lot = floor(x / plot) + near
            val root = lot * plot + rounded(plot * (0.25f + chance(lot, 21f) * 0.5f))
            if (chance(lot, 20f) < 0.22f || edge(root - h * 0.1f) < 0.9f || edge(root + h * 0.1f) < 0.9f) continue
            val bloom = rounded(h * (0.2f + chance(lot, 22f) * 0.36f))
            val dx = x - root
            val dy = y - bloom
            val r = max(1f, h * (0.075f + chance(lot, 23f) * 0.05f))
            val reach = hypotF(dx, dy)
            if (reach <= r * 0.5f) return Drawn(1f, FolderTone.Near)
            val head = if (chance(lot, 24f) > 0.55f) {
                val rim = rounded(-(r * 1.1f))
                abs(dx) <= r * 1.2f && dy >= rim && abs(dx) + dy <= r * 1.6f && (dy > rim || dx.toInt() % 2 == 0)
            } else {
                reach <= r * 1.5f
            }
            if (head) return Drawn(1f, FolderTone.Light)
            if (dx == 0f && y > bloom) return Drawn(1f, FolderTone.Middle)
            val leaf = dy - h * (0.24f + chance(lot, 25f) * 0.12f)
            if (abs(abs(dx) - abs(leaf) - 1f) < 0.6f && abs(dx) < h * 0.1f && leaf <= 0f) {
                return Drawn(1f, FolderTone.Middle)
            }
        }
        val blade = chance(x, 30f) * 0.6f + noise(x / 5f, 31f) * 0.4f
        val top = h * (1f - 0.12f - blade * 0.24f)
        if (y >= top) {
            return Drawn(0.95f, if (chance(x, 32f) > 0.5f) FolderTone.Near else FolderTone.Middle)
        }
        val hill = h * (0.86f - noise(x / (h * 1.6f), 33f) * 0.34f)
        return if (y >= hill) Drawn(0.4f, FolderTone.Far) else EmptyCell
    }

    private fun contour(x: Float, y: Float): Drawn {
        val scale = h * 0.95f
        fun band(bx: Float, by: Float): Float {
            val broad = noise(bx / scale, by / scale * 1.2f) * 0.88f
            val fine = noise(bx / scale * 1.9f, by / scale * 1.9f + 50f) * 0.12f
            return floor((broad + fine) * 9f)
        }
        val here = band(x, y)
        val right = band(x + 1f, y)
        val under = band(x, y + 1f)
        val ends = smooth(min(y + 1f, h - y) / (h * 0.16f))
        if (right != here || under != here) {
            val line = maxOf(here, right, under)
            val tone = when {
                line <= 3f -> FolderTone.Far
                line <= 5f -> FolderTone.Middle
                line <= 6f -> FolderTone.Near
                else -> FolderTone.Light
            }
            return Drawn(ends, tone)
        }
        return if (here >= 6f) Drawn(0.22f * ends, FolderTone.Near) else EmptyCell
    }

    private fun weave(x: Float, y: Float): Drawn {
        val tile = 12f
        val bands = max(1f, floor((h - 2f) / tile))
        val pad = floor((h - bands * tile) / 2f)
        val inner = y - pad
        if (inner < 0f || inner >= bands * tile) {
            return if (inner == -2f || inner == bands * tile + 1f) Drawn(1f, FolderTone.Far) else EmptyCell
        }
        val across = x - floor((w - tile) / 2f)
        val tx = floor(across / tile)
        val ty = floor(inner / tile)
        fun fold(value: Float): Float {
            val v = wrap(value, tile)
            return min(v, tile - 1f - v)
        }
        val a = fold(across)
        val b = fold(inner)
        val lo = min(a, b)
        val hi = max(a, b)
        val ring = wrap(floor(lo + hi + dice[0] * 5f), 4f)
        if (!(ring < 2f || chance(lo, hi) > 0.68f)) return EmptyCell
        val sum = lo + hi
        val tone = when {
            sum >= 9f -> FolderTone.Light
            sum >= 6f -> FolderTone.Near
            wrap(tx + ty, 2f) == 0f -> FolderTone.Middle
            else -> FolderTone.Far
        }
        return Drawn(1f, tone)
    }
}
