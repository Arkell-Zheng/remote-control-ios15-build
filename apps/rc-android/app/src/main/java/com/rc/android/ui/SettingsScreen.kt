package com.rc.android.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.TextButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInParent
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rc.android.model.AppLanguage
import com.rc.android.model.NetworkCheckItem
import com.rc.android.model.NetworkCheckLevel
import com.rc.android.model.NetworkCheckPhase
import com.rc.android.model.OwnRelay
import com.rc.android.model.ThemeMode
import com.rc.android.update.UpdatePhase
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

@Composable
fun SettingsScreen(
    localDeviceId: String,
    customName: String,
    modelName: String,
    maxNameLen: Int,
    onSetName: (String) -> Unit,
    themeMode: ThemeMode,
    onSetThemeMode: (ThemeMode) -> Unit,
    appLanguage: AppLanguage,
    onSetAppLanguage: (AppLanguage) -> Unit,
    easyTier: com.rc.android.model.EasyTierState,
    onRoomSave: (com.rc.android.model.EasyTierRoom, Boolean) -> Boolean,
    onRoomInstall: (Boolean) -> Unit,
    onRoomScan: () -> Unit,
    ownRelays: List<OwnRelay>,
    onSetPrimaryRelay: (String) -> Unit,
    networkCheck: NetworkCheckPhase,
    onRunNetworkCheck: () -> Unit,
    onCopyNetworkReport: () -> Unit,
    version: String,
    update: UpdatePhase,
    onCheckUpdate: () -> Unit,
    onUpdateNow: () -> Unit,
    onCancelUpdate: () -> Unit,
    onRetryUpdate: () -> Unit,
    onInstall: () -> Unit,
    onOpenReleaseNotes: () -> Unit = {},
    onBack: () -> Unit,
) {
    val c = RcThemeColors.current
    val s = RcL10n.current
    Box(
        modifier = Modifier.fillMaxSize(),
        contentAlignment = Alignment.TopCenter,
    ) {
        AmbientWallpaperBackground()

        Column(
            modifier = Modifier
                .fillMaxSize()
                .widthIn(max = 640.dp)
                .statusBarsPadding()
                .navigationBarsPadding(),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(52.dp)
                    .padding(horizontal = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                NavBackButton(onClick = onBack)
                Text(
                    text = s.settings,
                    color = c.label,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }

            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                SectionHead(s.secThisDevice)
                SettingsGroup {
                    NameRow(customName, modelName, maxNameLen, onSetName)
                    if (localDeviceId.isNotBlank()) {
                        HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                        DeviceIdRow(localDeviceId)
                    }
                }
                Footnote(s.deviceNameFootnote)

                Spacer(Modifier.height(22.dp))
                SectionHead(s.secAppearance)
                SettingsGroup {
                    SegmentedSettingRow(
                        title = s.themeTitle,
                        options = listOf(
                            ThemeMode.System to s.themeSystem,
                            ThemeMode.Light to s.themeLight,
                            ThemeMode.Dark to s.themeDark,
                        ),
                        selected = themeMode,
                        onSelect = onSetThemeMode,
                    )
                    HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                    SegmentedSettingRow(
                        title = s.langTitle,
                        options = listOf(
                            AppLanguage.System to s.langSystem,
                            AppLanguage.Zh to s.langZh,
                            AppLanguage.En to s.langEn,
                        ),
                        selected = appLanguage,
                        onSelect = onSetAppLanguage,
                    )
                }

                if (ownRelays.isNotEmpty()) {
                    Spacer(Modifier.height(22.dp))
                    SectionHead(s.secPrimaryRelay)
                    SettingsGroup {
                        val none = ownRelays.none { it.primary }
                        ChoiceRow(s.relayAuto, selected = none) { if (!none) onSetPrimaryRelay("") }
                        ownRelays.forEach { r ->
                            HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                            ChoiceRow(r.host, selected = r.primary) { if (!r.primary) onSetPrimaryRelay(r.url) }
                        }
                    }
                    Footnote(
                        if (ownRelays.any { it.primary }) s.relayPrimaryFootnote
                        else s.relayAutoFootnote,
                    )
                }

                Spacer(Modifier.height(22.dp))
                SectionHead(s.secNetwork)
                SettingsGroup {
                    NetworkCheckGroup(
                        phase = networkCheck,
                        onRun = onRunNetworkCheck,
                        onCopy = onCopyNetworkReport,
                    )
                }
                Footnote(s.netCheckFootnote)

                Spacer(Modifier.height(22.dp))
                SectionHead(if (s.isEn) "Plugins" else "插件")
                RoomPluginSettings(easyTier, onRoomSave, onRoomInstall, onRoomScan)
                Spacer(Modifier.height(22.dp))
                SectionHead(s.secAbout)
                SettingsGroup {
                    AboutRow(version, update, onCheckUpdate, onUpdateNow, onCancelUpdate, onRetryUpdate, onInstall, onOpenReleaseNotes)
                }
                Spacer(Modifier.height(24.dp))
            }
        }
    }
}

@Composable
private fun RoomPluginSettings(state: com.rc.android.model.EasyTierState,
    save: (com.rc.android.model.EasyTierRoom, Boolean) -> Boolean, install: (Boolean) -> Unit, scan: () -> Unit) {
    val en = RcL10n.current.isEn
    var open by remember { mutableStateOf(false) }
    var advanced by remember { mutableStateOf(false) }
    var name by remember(state.room) { mutableStateOf(state.room?.name.orEmpty()) }
    var secret by remember(state.room) { mutableStateOf(state.room?.password.orEmpty()) }
    var peers by remember(state.room) { mutableStateOf(state.room?.peers?.joinToString("\n") ?: "tcp://easytier.weiai.org.cn:11010\ntcp://225284.xyz:11010") }
    var error by remember(state.room) { mutableStateOf(false) }
    val buildRoom = {
        com.rc.android.model.EasyTierRoom(name, secret, peers.lines().map(String::trim).filter(String::isNotEmpty))
    }
    SettingsGroup {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            TextButton(onClick = { open = !open }) { Text("EasyTier") }
            Text(
                when {
                    state.busy -> if (en) "Downloading…" else "正在下载…"
                    state.enabled -> if (en) "On" else "已开启"
                    else -> if (en) "Off" else "已关闭"
                },
                color = RcThemeColors.current.label2,
                fontSize = 13.sp,
            )
        }
        if (open) {
            Column(Modifier.padding(horizontal = 14.dp, vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(if (en) "Enable EasyTier" else "启用 EasyTier")
                    Switch(state.enabled, { enable ->
                        error = !save(buildRoom(), enable)
                    }, enabled = !state.busy)
                }
                OutlinedTextField(
                    name, { name = it; error = false },
                    label = { Text(if (en) "Room name" else "房间名") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    secret, { secret = it; error = false },
                    label = { Text(if (en) "Room password" else "房间密码") },
                    singleLine = true,
                    visualTransformation = androidx.compose.ui.text.input.PasswordVisualTransformation(),
                    keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = androidx.compose.ui.text.input.KeyboardType.Password),
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = {
                        error = !save(buildRoom(), state.enabled)
                    }, enabled = !state.busy) {
                        Text(if (en) "Save" else "保存并应用")
                    }
                    if (state.busy) {
                        Text(
                            if (en) "Downloading & verifying plugin…" else "正在下载并校验插件…",
                            color = RcThemeColors.current.label2,
                            fontSize = 12.sp,
                        )
                    }
                }
                if (error) {
                    Text(
                        if (en) "Enter room name and password (and valid peers in Advanced)." else "请填写房间名和密码（高级设置中的节点地址需有效）。",
                        color = androidx.compose.material3.MaterialTheme.colorScheme.error,
                        fontSize = 12.sp,
                    )
                }
                TextButton(onClick = { advanced = !advanced }) {
                    Text(if (advanced) (if (en) "Hide Advanced" else "收起高级设置") else (if (en) "Advanced" else "高级设置"))
                }
                if (advanced) {
                    OutlinedTextField(
                        peers, { peers = it; error = false },
                        label = { Text(if (en) "Peers (one per line, blank for defaults)" else "节点（每行一个，留空用默认公共节点）") },
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row {
                        TextButton(onClick = scan, enabled = !state.busy) {
                            Text(if (en) "Scan room QR" else "扫码同步房间")
                        }
                        if (state.installed) {
                            TextButton(onClick = { install(false) }, enabled = !state.busy) {
                                Text(if (en) "Uninstall plugin" else "卸载插件")
                            }
                        }
                    }
                    Footnote(if (en) "Allow loopback traffic to bypass your proxy. Restart the app after reinstalling the plugin."
                        else "请让回环流量绕过代理。重新安装插件后请重启应用。")
                }
            }
        }
    }
}

@Composable
private fun SectionHead(text: String) {
    Text(
        text = text,
        color = RcThemeColors.current.label2,
        fontSize = 12.5.sp,
        fontWeight = FontWeight.Medium,
        modifier = Modifier.padding(start = 14.dp, bottom = 7.dp),
    )
}

@Composable
private fun Footnote(text: String) {
    Text(
        text = text,
        color = RcThemeColors.current.label3,
        fontSize = 12.sp,
        lineHeight = 17.sp,
        modifier = Modifier.padding(start = 14.dp, end = 14.dp, top = 7.dp),
    )
}

@Composable
private fun SettingsGroup(content: @Composable ColumnScope.() -> Unit) {
    LiquidGlassGroup(cornerRadius = 22.dp, content = content)
}

@Composable
private fun <T> SegmentedSettingRow(
    title: String,
    options: List<Pair<T, String>>,
    selected: T,
    onSelect: (T) -> Unit,
) {
    val c = RcThemeColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .padding(horizontal = 16.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(
            text = title,
            color = c.label,
            fontSize = 15.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        SettingsSegmentedControl(
            options = options,
            selected = selected,
            onSelect = onSelect,
        )
    }
}

@Composable
private fun <T> SettingsSegmentedControl(
    options: List<Pair<T, String>>,
    selected: T,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
) {
    val c = RcThemeColors.current
    val density = LocalDensity.current
    val pillShape = RoundedCornerShape(999.dp)
    val selectedIndex = options.indexOfFirst { it.first == selected }.coerceAtLeast(0)
    val tabBounds = remember { mutableStateMapOf<Int, Pair<Float, Float>>() }
    val activeBounds = tabBounds[selectedIndex]

    val thumbLeftPx = remember { Animatable(0f) }
    val thumbWidthPx = remember { Animatable(0f) }
    var hasInitialized by remember { mutableStateOf(false) }

    LaunchedEffect(activeBounds) {
        val (targetX, targetW) = activeBounds ?: return@LaunchedEffect
        if (!hasInitialized) {
            thumbLeftPx.snapTo(targetX)
            thumbWidthPx.snapTo(targetW)
            hasInitialized = true
        } else {
            val spec = spring<Float>(dampingRatio = 0.72f, stiffness = 460f)
            launch { thumbLeftPx.animateTo(targetX, spec) }
            launch { thumbWidthPx.animateTo(targetW, spec) }
        }
    }

    Box(
        modifier = modifier
            .clip(pillShape)
            .background(c.segTrack)
            .padding(3.dp),
    ) {
        if (activeBounds != null) {
            val drawLeftPx = if (hasInitialized) thumbLeftPx.value else activeBounds.first
            val drawWidthPx = if (hasInitialized) thumbWidthPx.value else activeBounds.second
            if (drawWidthPx > 1f) {
                Box(
                    modifier = Modifier
                        .offset { IntOffset(drawLeftPx.roundToInt(), 0) }
                        .width(with(density) { drawWidthPx.toDp() })
                        .height(28.dp)
                        .then(
                            if (!c.isDark) {
                                Modifier.shadow(
                                    elevation = 3.dp,
                                    shape = pillShape,
                                    ambientColor = Color(0x28000000),
                                    spotColor = Color(0x28000000),
                                )
                            } else {
                                Modifier
                            },
                        )
                        .clip(pillShape)
                        .background(c.segThumb)
                        .border(
                            width = 0.5.dp,
                            color = if (c.isDark) Color(0x2EFFFFFF) else Color(0x59FFFFFF),
                            shape = pillShape,
                        ),
                )
            }
        }

        Row(
            horizontalArrangement = Arrangement.spacedBy(2.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            options.forEachIndexed { index, (value, label) ->
                val isSelected = index == selectedIndex
                val textColor by animateColorAsState(
                    targetValue = if (isSelected) c.label else c.label2,
                    animationSpec = tween(180),
                    label = "segTextCol",
                )
                Box(
                    modifier = Modifier
                        .onGloballyPositioned { coords ->
                            val next = coords.positionInParent().x to coords.size.width.toFloat()
                            if (tabBounds[index] != next) {
                                tabBounds[index] = next
                            }
                        }
                        .clip(pillShape)
                        .height(28.dp)
                        .liquidPress(
                            pressedScale = 0.94f,
                            haptic = !isSelected,
                        ) {
                            if (!isSelected) onSelect(value)
                        }
                        .padding(horizontal = 10.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = label,
                        color = textColor,
                        style = TextStyle(
                            fontSize = 12.sp,
                            lineHeight = 14.sp,
                            fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Medium,
                            platformStyle = PlatformTextStyle(includeFontPadding = false),
                        ),
                        maxLines = 1,
                        softWrap = false,
                    )
                }
            }
        }
    }
}

@Composable
private fun NameRow(customName: String, modelName: String, maxLen: Int, onSetName: (String) -> Unit) {
    val c = RcThemeColors.current
    val s = RcL10n.current
    val focus = LocalFocusManager.current
    var text by remember(customName) { mutableStateOf(customName) }
    var focused by remember { mutableStateOf(false) }
    var savedTick by remember { mutableIntStateOf(0) }
    var showSaved by remember { mutableStateOf(false) }

    LaunchedEffect(savedTick) {
        if (savedTick == 0) return@LaunchedEffect
        showSaved = true
        delay(1_500L)
        showSaved = false
    }

    fun commit() {
        val cleaned = text.trim()
        val effective = if (cleaned == modelName) "" else cleaned
        if (effective != customName) {
            onSetName(cleaned)
            savedTick++
        }
        text = effective
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text = s.deviceNameLabel, color = c.label, fontSize = 15.sp, fontWeight = FontWeight.Medium)
        Spacer(Modifier.width(12.dp))
        AnimatedVisibility(visible = showSaved, enter = fadeIn(tween(120)), exit = fadeOut(tween(300))) {
            Text(
                text = s.savedTick,
                color = c.greenText,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.padding(end = 8.dp),
            )
        }
        Box(modifier = Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
            if (text.isEmpty() && !focused) {
                Text(
                    text = modelName,
                    color = c.label2,
                    fontSize = 15.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    textAlign = TextAlign.End,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            BasicTextField(
                value = text,
                onValueChange = { v -> text = v.replace("\n", "").take(maxLen) },
                singleLine = true,
                textStyle = TextStyle(color = c.label, fontSize = 15.sp, textAlign = TextAlign.End),
                cursorBrush = SolidColor(c.accent),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }),
                modifier = Modifier
                    .fillMaxWidth()
                    .onFocusChanged { st ->
                        if (focused && !st.isFocused) commit()
                        focused = st.isFocused
                    },
            )
        }
    }
}

@Composable
private fun DeviceIdRow(localDeviceId: String) {
    val c = RcThemeColors.current
    val s = RcL10n.current
    val ctx = LocalContext.current
    var copiedTick by remember { mutableIntStateOf(0) }
    var showCopied by remember { mutableStateOf(false) }

    LaunchedEffect(copiedTick) {
        if (copiedTick == 0) return@LaunchedEffect
        showCopied = true
        delay(1_500L)
        showCopied = false
    }

    val shortId = remember(localDeviceId) {
        if (localDeviceId.length > 16) {
            "${localDeviceId.take(8)}…${localDeviceId.takeLast(8)}"
        } else {
            localDeviceId
        }
    }

    fun copyId() {
        val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        cm?.setPrimaryClip(ClipData.newPlainText("device_id", localDeviceId))
        copiedTick++
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .liquidPress(pressedScale = 0.985f, onClick = { copyId() })
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text = s.deviceIdLabel, color = c.label, fontSize = 15.sp, fontWeight = FontWeight.Medium)
        Spacer(Modifier.width(12.dp))
        Text(
            text = shortId,
            color = c.label2,
            fontSize = 13.sp,
            fontFamily = FontFamily.Monospace,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.End,
            modifier = Modifier.weight(1f),
        )
        Spacer(Modifier.width(10.dp))
        Text(
            text = if (showCopied) s.copiedTick else s.copyBtn,
            color = if (showCopied) c.greenText else c.accent,
            fontSize = 13.sp,
            fontWeight = FontWeight.SemiBold,
        )
    }
}

@Composable
private fun ChoiceRow(text: String, selected: Boolean, onClick: () -> Unit) {
    val c = RcThemeColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 50.dp)
            .liquidPress(pressedScale = 0.985f, onClick = onClick)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = text,
            color = c.label,
            fontSize = 15.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (selected) {
            Text(
                text = "✓",
                color = c.label,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }
    }
}

@Composable
private fun NetworkCheckGroup(
    phase: NetworkCheckPhase,
    onRun: () -> Unit,
    onCopy: () -> Unit,
) {
    val c = RcThemeColors.current
    val s = RcL10n.current
    var collapsed by remember { mutableStateOf(false) }
    LaunchedEffect(phase) {
        if (phase is NetworkCheckPhase.Running) {
            collapsed = false
        }
    }
    val hasItems = phase is NetworkCheckPhase.Done && phase.report.checks.isNotEmpty()
    val desc = when (phase) {
        NetworkCheckPhase.Idle -> s.netCheckIdle
        NetworkCheckPhase.Running -> s.netCheckRunning
        is NetworkCheckPhase.Done -> {
            val sec = "%.1f".format(phase.report.elapsedMs / 1000.0)
            "${phase.report.summary} · ${sec}s"
        }
        is NetworkCheckPhase.Failed -> "${s.netCheckFailedPrefix}${phase.message}"
    }
    val descColor = when (phase) {
        is NetworkCheckPhase.Failed -> c.redText
        is NetworkCheckPhase.Done -> levelColor(phase.report.level, c, neutral = c.label2)
        else -> c.label2
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .then(
                if (hasItems) Modifier.clickable { collapsed = !collapsed } else Modifier,
            )
            .heightIn(min = 64.dp)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(text = s.netCheckTitle, color = c.label, fontSize = 15.sp, fontWeight = FontWeight.Medium)
            Text(
                text = desc,
                color = descColor,
                fontSize = 12.sp,
                lineHeight = 17.sp,
            )
        }
        Spacer(Modifier.width(10.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            when (phase) {
                NetworkCheckPhase.Idle -> PillButton(s.netCheckStart, onClick = onRun)
                NetworkCheckPhase.Running -> PillButton(s.netCheckBusy, enabled = false, onClick = {})
                is NetworkCheckPhase.Done -> {
                    if (hasItems) {
                        PillButton(if (collapsed) s.netCheckExpand else s.netCheckCollapse, onClick = { collapsed = !collapsed })
                    }
                    PillButton(s.netCheckRetest, onClick = onRun)
                }
                is NetworkCheckPhase.Failed -> PillButton(s.retry, onClick = onRun)
            }
        }
    }

    AnimatedVisibility(
        visible = hasItems && !collapsed,
        enter = expandVertically(animationSpec = tween(200)) + fadeIn(animationSpec = tween(160)),
        exit = shrinkVertically(animationSpec = tween(180)) + fadeOut(animationSpec = tween(120)),
    ) {
        val checks = (phase as? NetworkCheckPhase.Done)?.report?.checks.orEmpty()
        Column(modifier = Modifier.fillMaxWidth()) {
            checks.forEach { item ->
                HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                NetworkCheckItemRow(item)
            }
            HairlineDivider(modifier = Modifier.padding(start = 16.dp))
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                PillButton(s.netCheckCopyReport, onClick = onCopy)
            }
        }
    }
}

@Composable
private fun NetworkCheckItemRow(item: NetworkCheckItem) {
    val c = RcThemeColors.current
    val dotColor = levelColor(item.level, c, neutral = c.label2)
    val valColor = levelColor(item.level, c, neutral = c.label2)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 11.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                modifier = Modifier
                    .size(7.dp)
                    .clip(CircleShape)
                    .background(dotColor),
            )
            Spacer(Modifier.width(9.dp))
            Text(
                text = item.title,
                color = c.label,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Spacer(Modifier.width(8.dp))
            Text(
                text = item.value,
                color = valColor,
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
            )
        }
        if (item.detail.isNotEmpty()) {
            Text(
                text = item.detail,
                color = c.label2,
                fontSize = 12.sp,
                lineHeight = 17.sp,
                modifier = Modifier.padding(start = 16.dp, top = 3.dp),
            )
        }
    }
}

private fun levelColor(level: NetworkCheckLevel, c: RcColorPalette, neutral: Color): Color =
    when (level) {
        NetworkCheckLevel.Ok -> c.greenText
        NetworkCheckLevel.Info -> neutral
        NetworkCheckLevel.Warn -> c.warnText
        NetworkCheckLevel.Error -> c.redText
    }

@Composable
private fun AboutRow(
    version: String,
    phase: UpdatePhase,
    onCheck: () -> Unit,
    onUpdateNow: () -> Unit,
    onCancel: () -> Unit,
    onRetry: () -> Unit,
    onInstall: () -> Unit,
    onOpenReleaseNotes: () -> Unit = {},
) {
    val c = RcThemeColors.current
    val s = RcL10n.current
    val desc = when (phase) {
        UpdatePhase.Idle -> s.updIdle
        UpdatePhase.Checking -> s.updChecking
        UpdatePhase.UpToDate -> s.updUpToDate
        is UpdatePhase.Available -> {
            val note = phase.m.notes.lineSequence().firstOrNull()?.trim().orEmpty()
            if (note.isEmpty()) "${s.updFoundPrefix}${phase.m.version}" else "${s.updFoundPrefix}${phase.m.version} · $note"
        }
        is UpdatePhase.Downloading -> {
            val mb = { b: Long -> "%.1f".format(b / 1e6) }
            if (phase.total > 0) {
                val pct = (phase.done * 100 / phase.total).coerceIn(0, 100)
                if (s.isEn) {
                    "${s.updDownloadingPrefix}${phase.m.version} · $pct% (${mb(phase.done)} / ${mb(phase.total)} MB)"
                } else {
                    "${s.updDownloadingPrefix}${phase.m.version} · $pct%（${mb(phase.done)} / ${mb(phase.total)} MB）"
                }
            } else {
                if (s.isEn) {
                    "${s.updDownloadingPrefix}${phase.m.version} (${mb(phase.done)} MB)…"
                } else {
                    "${s.updDownloadingPrefix}${phase.m.version}（${mb(phase.done)} MB）…"
                }
            }
        }
        is UpdatePhase.Ready -> "v${phase.m.version}${s.updReadySuffix}"
        is UpdatePhase.Failed -> "${s.updFailedPrefix}${phase.message}"
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 64.dp)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(
            modifier = Modifier
                .weight(1f)
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = onOpenReleaseNotes,
                ),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(text = "Remote Control v$version", color = c.label, fontSize = 15.sp, fontWeight = FontWeight.Medium)
            Text(
                text = desc,
                color = if (phase is UpdatePhase.Failed) c.redText else c.label2,
                fontSize = 12.sp,
                lineHeight = 17.sp,
            )
        }
        Spacer(Modifier.width(10.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            when (phase) {
                UpdatePhase.Idle -> PillButton(s.updCheckBtn, onClick = onCheck)
                UpdatePhase.Checking -> PillButton(s.updCheckingBtn, enabled = false, onClick = {})
                UpdatePhase.UpToDate -> PillButton(s.updRecheckBtn, onClick = onCheck)
                is UpdatePhase.Available -> PillButton(s.updNowBtn, primary = true, onClick = onUpdateNow)
                is UpdatePhase.Downloading -> if (phase.cancelling) {
                    PillButton(if (s.isEn) "Cancelling…" else "取消中…", enabled = false, onClick = {})
                } else {
                    PillButton(s.cancel, onClick = onCancel)
                }
                is UpdatePhase.Ready -> PillButton(s.updInstallBtn, primary = true, onClick = onInstall)
                is UpdatePhase.Failed -> PillButton(s.retry, onClick = onRetry)
            }
        }
    }
}

@Composable
private fun PillButton(text: String, primary: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    val c = RcThemeColors.current
    val shape = RoundedCornerShape(999.dp)
    Box(
        modifier = Modifier
            .clip(shape)
            .then(
                if (primary) {
                    Modifier.background(Brush.verticalGradient(listOf(c.primaryTop, c.primaryBottom)))
                } else {
                    Modifier.background(c.bgField)
                },
            )
            .liquidPress(enabled = enabled, pressedScale = 0.94f, onClick = onClick)
            .padding(horizontal = 13.dp, vertical = 6.dp),
    ) {
        Text(
            text = text,
            color = when {
                primary -> c.onPrimary
                enabled -> c.label
                else -> c.label3
            },
            fontSize = 12.5.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
        )
    }
}
