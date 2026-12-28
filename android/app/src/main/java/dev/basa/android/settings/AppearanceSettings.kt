package dev.basa.android.settings

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.BasaIconButton
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.LocalBasaColors
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

@Composable
fun AppearanceSettings(workspace: Workspace) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val look by workspace.deviceSettings.look.collectAsState()
    var working by remember { mutableStateOf(false) }
    var importing by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    var warnings by remember { mutableStateOf<List<String>>(emptyList()) }
    var languageVersion by remember { mutableIntStateOf(0) }
    var languageBusy by remember { mutableStateOf(false) }
    var languageError by remember { mutableStateOf(false) }
    val language = remember(languageVersion) { currentLanguage() }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        if (importing) return@rememberLauncherForActivityResult
        importing = true
        message = null
        scope.launch {
            try {
                warnings = workspace.deviceSettings.importTheme(uri)
                workspace.preferencesChanged()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                warnings = emptyList()
                message = error.message?.takeIf { it.isNotBlank() }
                    ?: context.getString(R.string.settings_theme_error_unreadable)
            } finally {
                importing = false
            }
        }
    }

    fun themeAction(work: suspend () -> Unit) {
        if (working) return
        working = true
        message = null
        scope.launch {
            try {
                work()
                workspace.preferencesChanged()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                message = error.message?.takeIf { it.isNotBlank() }
                    ?: context.getString(R.string.settings_theme_error_unknown_theme)
            } finally {
                working = false
            }
        }
    }

    val appearanceOptions = listOf(
        "system" to stringResource(R.string.settings_appearance_system),
        "light" to stringResource(R.string.settings_appearance_light),
        "dark" to stringResource(R.string.settings_appearance_dark),
    )
    val themed = look.active != null
    val modeEnabled = !themed && !working

    Column(verticalArrangement = Arrangement.spacedBy(0.dp)) {
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val useMenu = maxWidth < 300.dp || LocalDensity.current.fontScale >= 1.5f
            if (useMenu) {
                SettingsChoiceRow(
                    label = stringResource(R.string.settings_appearance_mode),
                    value = look.mode,
                    options = appearanceOptions,
                    enabled = modeEnabled,
                    onSelect = { mode -> themeAction { workspace.deviceSettings.setAppearance(mode) } },
                )
            } else {
                Column {
                    Text(
                        text = stringResource(R.string.settings_appearance_mode),
                        style = MaterialTheme.typography.labelLarge,
                        color = colors.secondary,
                        modifier = Modifier.padding(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 4.dp),
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        for ((value, label) in appearanceOptions) {
                            AppearanceOption(
                                mode = value,
                                label = label,
                                selected = look.mode == value,
                                enabled = modeEnabled,
                                onClick = { themeAction { workspace.deviceSettings.setAppearance(value) } },
                                modifier = Modifier.weight(1f),
                            )
                        }
                    }
                }
            }
        }
        if (themed) {
            Text(
                text = stringResource(R.string.settings_theme_locked_explanation),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
                modifier = Modifier.padding(start = 14.dp, end = 14.dp, top = 4.dp, bottom = 8.dp),
            )
        }
        HorizontalDivider(color = colors.line, modifier = Modifier.padding(vertical = 4.dp))
        Text(
            text = stringResource(R.string.settings_theme_section),
            style = MaterialTheme.typography.labelLarge,
            color = colors.secondary,
            modifier = Modifier.padding(start = 14.dp, end = 14.dp, top = 8.dp, bottom = 2.dp),
        )
        SettingsSelectableRow(
            title = stringResource(R.string.settings_theme_default),
            selected = look.active == null,
            enabled = !working && !importing,
            onClick = { themeAction { workspace.deviceSettings.selectTheme(null) } },
        )

        val bundled = look.themes.filter { it.bundled }
        if (bundled.isNotEmpty()) {
            Text(
                text = stringResource(R.string.settings_theme_bundled),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
                modifier = Modifier.padding(start = 14.dp, end = 14.dp, top = 8.dp, bottom = 2.dp),
            )
            for (theme in bundled) {
                ThemeRow(
                    theme = theme,
                    selected = look.active?.id == theme.id,
                    enabled = !working && !importing,
                    onSelect = { themeAction { workspace.deviceSettings.selectTheme(theme.id) } },
                )
            }
        }

        val imported = look.themes.filter { !it.bundled }
        if (imported.isNotEmpty()) {
            Text(
                text = stringResource(R.string.settings_theme_imported),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
                modifier = Modifier.padding(start = 14.dp, end = 14.dp, top = 8.dp, bottom = 2.dp),
            )
            for (theme in imported) {
                ThemeRow(
                    theme = theme,
                    selected = look.active?.id == theme.id,
                    enabled = !working && !importing,
                    onSelect = { themeAction { workspace.deviceSettings.selectTheme(theme.id) } },
                    trailing = {
                        BasaIconButton(
                            icon = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                            label = stringResource(R.string.settings_theme_remove, theme.name),
                            enabled = !working && !importing,
                            onClick = {
                                themeAction {
                                    workspace.deviceSettings.removeTheme(theme.id)
                                    warnings = emptyList()
                                }
                            },
                        )
                    },
                )
            }
        }

        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OutlinedButton(
                onClick = {
                    message = null
                    picker.launch(arrayOf("application/json"))
                },
                enabled = !working && !importing,
            ) {
                if (importing) {
                    ActivityMark(ActivityKind.Checking, Modifier.size(18.dp))
                    Spacer(Modifier.width(8.dp))
                }
                Text(
                    stringResource(
                        if (importing) R.string.settings_theme_importing else R.string.settings_theme_import,
                    ),
                )
            }
        }
        message?.let { text ->
            Text(
                text = text,
                style = MaterialTheme.typography.bodySmall,
                color = colors.danger,
                modifier = Modifier.padding(start = 14.dp, end = 14.dp, bottom = 8.dp),
            )
        }
        if (warnings.isNotEmpty()) {
            Column(
                modifier = Modifier.fillMaxWidth().padding(start = 14.dp, end = 14.dp, bottom = 8.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(
                    text = stringResource(R.string.settings_theme_contrast_warnings),
                    style = MaterialTheme.typography.labelLarge,
                    color = colors.secondary,
                )
                for (warning in warnings) {
                    Text(text = warning, style = MaterialTheme.typography.bodySmall, color = colors.secondary)
                }
            }
        }

        HorizontalDivider(color = colors.line, modifier = Modifier.padding(vertical = 4.dp))
        SettingsChoiceRow(
            label = stringResource(R.string.settings_language),
            value = language,
            options = listOf(
                "system" to stringResource(R.string.settings_language_system),
                "en" to stringResource(R.string.settings_language_english),
                "ko" to stringResource(R.string.settings_language_korean),
            ),
            enabled = !languageBusy,
            onSelect = { tag ->
                if (!languageBusy) {
                    languageBusy = true
                    languageError = false
                    scope.launch {
                        try {
                            changeLanguage(workspace, tag)
                            languageVersion += 1
                        } catch (error: CancellationException) {
                            throw error
                        } catch (_: Throwable) {
                            languageError = true
                        } finally {
                            languageBusy = false
                        }
                    }
                }
            },
        )
        if (languageError) {
            Text(
                text = stringResource(R.string.settings_language_failed),
                style = MaterialTheme.typography.bodySmall,
                color = colors.danger,
                modifier = Modifier.padding(start = 14.dp, end = 14.dp, bottom = 8.dp),
            )
        }
    }
}

@Composable
private fun ThemeRow(
    theme: Palette,
    selected: Boolean,
    enabled: Boolean,
    onSelect: () -> Unit,
    trailing: (@Composable () -> Unit)? = null,
) {
    val appearance = stringResource(
        if (theme.appearance == "dark") R.string.settings_theme_dark else R.string.settings_theme_light,
    )
    val origin = theme.origin?.get("name")?.takeIf { it.isNotBlank() }
    val summary = if (origin != null) stringResource(R.string.settings_theme_summary, appearance, origin) else appearance
    SettingsSelectableRow(
        title = theme.name,
        summary = summary,
        selected = selected,
        enabled = enabled,
        trailing = trailing,
        onClick = onSelect,
    )
}

@Composable
private fun AppearanceOption(
    mode: String,
    label: String,
    selected: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalBasaColors.current
    val selectedState = stringResource(R.string.settings_appearance_selected)
    Column(
        modifier = modifier.heightIn(min = 48.dp)
            .selectable(selected = selected, enabled = enabled, role = Role.RadioButton, onClick = onClick)
            .semantics {
                if (selected) stateDescription = selectedState
            }
            .padding(vertical = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            modifier = Modifier.fillMaxWidth().height(60.dp)
                .border(if (selected) 2.dp else 0.5.dp, if (selected) colors.accent else colors.line, RoundedCornerShape(10.dp))
                .clip(RoundedCornerShape(10.dp)),
        ) {
            when (mode) {
                "system" -> Row(Modifier.fillMaxSize()) {
                    AppearanceSchematic(dark = false, compact = true, modifier = Modifier.weight(1f))
                    AppearanceSchematic(dark = true, compact = true, modifier = Modifier.weight(1f))
                }
                "light" -> AppearanceSchematic(dark = false, compact = false, modifier = Modifier.fillMaxSize())
                else -> AppearanceSchematic(dark = true, compact = false, modifier = Modifier.fillMaxSize())
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = label,
                style = MaterialTheme.typography.bodySmall,
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                color = if (selected) colors.ink else colors.secondary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (selected) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.padding(start = 4.dp).size(16.dp),
                )
            }
        }
    }
}

@Composable
private fun AppearanceSchematic(dark: Boolean, compact: Boolean, modifier: Modifier = Modifier) {
    val scheme = if (dark) darkColorScheme() else lightColorScheme()
    val accent = scheme.primary
    Row(
        modifier = modifier.padding(if (compact) 5.dp else 8.dp),
        horizontalArrangement = Arrangement.spacedBy(if (compact) 4.dp else 6.dp),
    ) {
        Box(
            Modifier.width(if (compact) 6.dp else 12.dp).height(if (compact) 46.dp else 42.dp)
                .background(scheme.surfaceVariant, RoundedCornerShape(3.dp)),
        )
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(if (compact) 3.dp else 5.dp),
        ) {
            Box(
                Modifier.width(if (compact) 16.dp else 30.dp).height(4.dp)
                    .background(scheme.onSurface.copy(alpha = 0.8f), RoundedCornerShape(2.dp)),
            )
            Box(
                Modifier.width(if (compact) 24.dp else 48.dp).height(3.dp)
                    .background(scheme.onSurfaceVariant.copy(alpha = 0.45f), RoundedCornerShape(2.dp)),
            )
            Box(
                Modifier.width(if (compact) 18.dp else 40.dp).height(3.dp)
                    .background(scheme.onSurfaceVariant.copy(alpha = 0.45f), RoundedCornerShape(2.dp)),
            )
            Spacer(Modifier.height(2.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(if (compact) 6.dp else 8.dp).background(accent, CircleShape))
                Spacer(Modifier.width(4.dp))
                Box(
                    Modifier.width(if (compact) 12.dp else 24.dp).height(3.dp)
                        .background(scheme.onSurfaceVariant.copy(alpha = 0.45f), RoundedCornerShape(2.dp)),
                )
            }
        }
    }
}

@Composable
fun EditorSettings(workspace: Workspace) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val look by workspace.deviceSettings.look.collectAsState()
    var prefs by remember { mutableStateOf<JSONObject?>(null) }
    var loading by remember { mutableStateOf(true) }
    var loadFailed by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    var saveError by remember { mutableStateOf<String?>(null) }
    var refresh by remember { mutableIntStateOf(0) }

    LaunchedEffect(refresh) {
        loading = true
        loadFailed = false
        try {
            prefs = workspace.editorPreferences()
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            prefs = null
            loadFailed = true
        } finally {
            loading = false
        }
    }

    fun save(patch: JSONObject) {
        if (saving) return
        saving = true
        saveError = null
        scope.launch {
            try {
                prefs = workspace.setEditorPreferences(patch)
                workspace.preferencesChanged()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                saveError = workspace.message(error)
            } finally {
                saving = false
            }
        }
    }

    if (loading) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(vertical = 20.dp),
            horizontalArrangement = Arrangement.Center,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ActivityMark(ActivityKind.Checking, Modifier.size(22.dp))
            Spacer(Modifier.width(10.dp))
            Text(stringResource(R.string.foundation_loading), style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
        }
        return
    }
    if (loadFailed) {
        Box(Modifier.fillMaxWidth().padding(16.dp)) {
            FailureState(
                message = context.getString(R.string.settings_editor_corrupt),
                onRetry = { refresh += 1 },
            )
        }
        return
    }

    val values = prefs ?: JSONObject()
    val font = values.optString("font", "sans")
    val accent = values.optString("accent", "sage")
    val colorful = values.optBoolean("colorful", true)
    val spellcheck = values.optBoolean("spellcheck", true)
    val typography = values.optBoolean("typography", true)
    val readingMode = values.optBoolean("readingMode", false)
    val themed = look.active != null

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SettingsGroup(title = stringResource(R.string.settings_editor_look)) {
            SettingsChoiceRow(
                label = stringResource(R.string.settings_editor_font),
                value = font,
                options = listOf(
                    "sans" to stringResource(R.string.settings_font_sans),
                    "serif" to stringResource(R.string.settings_font_serif),
                    "mono" to stringResource(R.string.settings_font_mono),
                ),
                enabled = !saving,
                onSelect = { value -> save(JSONObject().put("font", value)) },
            )
            SettingsChoiceRow(
                label = stringResource(R.string.settings_editor_accent),
                value = accent,
                options = listOf(
                    "sage" to stringResource(R.string.settings_accent_sage),
                    "ember" to stringResource(R.string.settings_accent_ember),
                    "ocean" to stringResource(R.string.settings_accent_ocean),
                    "aqua" to stringResource(R.string.settings_accent_aqua),
                    "violet" to stringResource(R.string.settings_accent_violet),
                    "forest" to stringResource(R.string.settings_accent_forest),
                    "rose" to stringResource(R.string.settings_accent_rose),
                    "amber" to stringResource(R.string.settings_accent_amber),
                    "graphite" to stringResource(R.string.settings_accent_graphite),
                ),
                enabled = !themed && !saving,
                onSelect = { value -> save(JSONObject().put("accent", value)) },
            )
            if (themed) {
                Text(
                    text = stringResource(R.string.settings_editor_accent_locked),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                    modifier = Modifier.padding(start = 14.dp, end = 14.dp, bottom = 8.dp),
                )
            }
            SettingsToggleRow(
                title = stringResource(R.string.settings_editor_colorful),
                checked = colorful,
                enabled = !saving,
                onChange = { value -> save(JSONObject().put("colorful", value)) },
            )
        }
        SettingsGroup(
            title = stringResource(R.string.settings_editor_typing),
            footer = stringResource(R.string.settings_editor_local_footer),
        ) {
            SettingsToggleRow(
                title = stringResource(R.string.settings_editor_spelling),
                checked = spellcheck,
                enabled = !saving,
                onChange = { value -> save(JSONObject().put("spellcheck", value)) },
            )
            SettingsToggleRow(
                title = stringResource(R.string.settings_editor_typography),
                checked = typography,
                enabled = !saving,
                onChange = { value -> save(JSONObject().put("typography", value)) },
            )
            SettingsToggleRow(
                title = stringResource(R.string.settings_editor_read_only),
                checked = readingMode,
                enabled = !saving,
                onChange = { value -> save(JSONObject().put("readingMode", value)) },
            )
        }
        if (saving) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(vertical = 6.dp),
                horizontalArrangement = Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                ActivityMark(ActivityKind.Writing, Modifier.size(20.dp))
                Spacer(Modifier.width(8.dp))
                Text(stringResource(R.string.foundation_loading), style = MaterialTheme.typography.bodySmall, color = colors.secondary)
            }
        }
        saveError?.let { text ->
            Text(
                text = text,
                style = MaterialTheme.typography.bodySmall,
                color = colors.danger,
                modifier = Modifier.padding(horizontal = 4.dp),
            )
        }
    }
}
