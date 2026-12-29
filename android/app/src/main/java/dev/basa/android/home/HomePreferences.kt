package dev.basa.android.home

import android.content.Context
import android.content.SharedPreferences

internal const val HOME_DRAWER_ALPHABETICAL = "drawer.alphabetical"
internal const val HOME_GRAPH_ORPHANS = "graph.orphans"
internal const val HOME_GRAPH_TAGS = "graph.tags"
internal const val HOME_GRAPH_HIERARCHY = "graph.hierarchy"
internal const val HOME_GRAPH_DEPTH = "graph.depth"

/** One device-local store for draw order, graph options and sealed folder records. */
fun homePreferences(context: Context): SharedPreferences = context.applicationContext.getSharedPreferences("home", Context.MODE_PRIVATE)
