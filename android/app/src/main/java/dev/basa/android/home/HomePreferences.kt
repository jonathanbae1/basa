package dev.basa.android.home

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.runtime.Composable
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import uniffi.basa_ffi.FfiPageNode

fun homePreferences(context: Context): SharedPreferences = context.applicationContext.getSharedPreferences("home", Context.MODE_PRIVATE)
