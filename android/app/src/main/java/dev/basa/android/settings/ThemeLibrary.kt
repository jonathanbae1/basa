package dev.basa.android.settings

import org.json.JSONObject

data class Palette(
    val id: String, val name: String, val appearance: String, val tokens: Map<String, String>,
    val shell: Map<String, String>, val origin: Map<String, String>?, val bundled: Boolean
)
data class Look(val mode: String = "system", val active: Palette? = null, val themes: List<Palette> = emptyList())

fun Palette.editorJson(): JSONObject = error("Unavailable")
