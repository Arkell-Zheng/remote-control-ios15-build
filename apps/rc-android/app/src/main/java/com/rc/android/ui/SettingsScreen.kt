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
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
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
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.material3.Text
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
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
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInParent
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
    devices: List<com.rc.android.model.DeviceItem>,
    unlockVaultMeta: Map<String, com.rc.android.state.UnlockVaultMeta>,
    onSaveUnlockCredential: (hostId: String, secret: String, isPin: Boolean, auto: Boolean) -> Boolean,
    onSetUnlockAuto: (hostId: String, auto: Boolean) -> Unit,
    onClearUnlockCredential: (hostId: String) -> Unit,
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

                Spacer(Modifier.height(22.dp))
                SectionHead(if (s.isEn) "Plugins" else "插件")
                RoomPluginSettings(easyTier, onRoomSave, onRoomInstall, onRoomScan)
                Spacer(Modifier.height(10.dp))
                AutoUnlockPluginSettings(
                    devices = devices,
                    vaultMeta = unlockVaultMeta,
                    onSave = onSaveUnlockCredential,
                    onSetAuto = onSetUnlockAuto,
                    onClear = onClearUnlockCredential,
                )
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

private const val EASYTIER_PLUGIN_REPO_URL = "https://github.com/Peteroooooooo/rc-easytier-plugin"

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun RoomPluginSettings(
    state: com.rc.android.model.EasyTierState,
    save: (com.rc.android.model.EasyTierRoom, Boolean) -> Boolean,
    install: (Boolean) -> Unit,
    scan: () -> Unit,
) {
    val c = RcThemeColors.current
    val en = RcL10n.current.isEn
    val ctx = LocalContext.current
    val focus = LocalFocusManager.current

    var open by remember { mutableStateOf(false) }
    var helpOpen by remember { mutableStateOf(false) }
    var advanced by remember { mutableStateOf(false) }
    var showPassword by remember { mutableStateOf(false) }
    var wasInstalling by remember { mutableStateOf(false) }
    var name by remember(state.room) { mutableStateOf(state.room?.name.orEmpty()) }
    var secret by remember(state.room) { mutableStateOf(state.room?.password.orEmpty()) }
    var selectedPublic by remember(state.room) {
        val saved = state.room?.peers
        mutableStateOf(
            if (saved == null) {
                com.rc.android.state.EASYTIER_PUBLIC_PEERS.map { it.url }.toSet()
            } else {
                com.rc.android.state.EASYTIER_PUBLIC_PEERS.map { it.url }.filter { it in saved }.toSet()
            },
        )
    }
    var customPeers by remember(state.room) {
        val presetUrls = com.rc.android.state.EASYTIER_PUBLIC_PEERS.map { it.url }.toSet()
        mutableStateOf(
            state.room?.peers.orEmpty().filterNot { it in presetUrls }.joinToString("\n"),
        )
    }
    var formError by remember(state.room) { mutableStateOf<String?>(null) }
    var savedTick by remember { mutableIntStateOf(0) }
    var showSaved by remember { mutableStateOf(false) }

    LaunchedEffect(savedTick) {
        if (savedTick == 0) return@LaunchedEffect
        showSaved = true
        delay(1_500L)
        showSaved = false
    }

    LaunchedEffect(state.op, state.installed) {
        if (state.op == com.rc.android.model.EasyTierOp.Installing) {
            wasInstalling = true
        } else if (wasInstalling && state.installed) {
            wasInstalling = false
            open = true
        } else if (!state.installed) {
            wasInstalling = false
            open = false
            advanced = false
        }
    }

    val buildRoom = {
        val pub = com.rc.android.state.EASYTIER_PUBLIC_PEERS.map { it.url }.filter { it in selectedPublic }
        val custom = customPeers.split(Regex("\\s+")).map(String::trim).filter(String::isNotEmpty)
        com.rc.android.model.EasyTierRoom(
            name = name,
            password = secret,
            peers = (pub + custom).distinct(),
        )
    }

    fun openRepo() {
        runCatching {
            ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(EASYTIER_PLUGIN_REPO_URL)))
        }
    }

    val badge: Triple<String, Color, Color>? = when {
        state.op == com.rc.android.model.EasyTierOp.Installing ->
            Triple(if (en) "Installing" else "安装中", c.warn.copy(alpha = 0.16f), c.warnText)
        state.op == com.rc.android.model.EasyTierOp.Uninstalling ->
            Triple(if (en) "Removing" else "卸载中", c.warn.copy(alpha = 0.16f), c.warnText)
        !state.installed && state.error != null ->
            Triple(if (en) "Failed" else "安装失败", c.redTint, c.redText)
        state.installed && state.enabled ->
            Triple(if (en) "On" else "已开启", c.green.copy(alpha = 0.16f), c.greenText)
        state.installed ->
            Triple(if (en) "Off" else "未启用", c.bgField, c.label2)
        else -> null
    }

    val desc = when {
        state.op == com.rc.android.model.EasyTierOp.Installing ->
            if (en) "Downloading & verifying plugin…" else "正在下载并校验插件…"
        state.op == com.rc.android.model.EasyTierOp.Uninstalling ->
            if (en) "Removing plugin…" else "正在卸载插件…"
        !state.installed && state.error != null -> state.error
        state.installed && state.enabled && !state.room?.name.isNullOrBlank() ->
            if (en) "Room: ${state.room?.name}" else "房间：${state.room?.name}"
        else -> if (en) "Mesh networking & cross-network discovery" else "异地组网与跨网设备发现"
    }
    val descColor = if (!state.installed && state.error != null) c.redText else c.label2

    SettingsGroup {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 64.dp)
                .padding(horizontal = 16.dp, vertical = 11.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(
                        text = "EasyTier",
                        color = c.label,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                    )
                    if (badge != null) {
                        val (label, bg, fg) = badge
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(bg)
                                .padding(horizontal = 7.dp, vertical = 2.dp),
                        ) {
                            Text(
                                text = label,
                                color = fg,
                                style = TextStyle(
                                    fontSize = 10.5.sp,
                                    lineHeight = 12.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    platformStyle = PlatformTextStyle(includeFontPadding = false),
                                ),
                                maxLines = 1,
                            )
                        }
                    }
                    Box(
                        modifier = Modifier
                            .size(19.dp)
                            .clip(CircleShape)
                            .background(if (helpOpen) c.accent.copy(alpha = 0.16f) else c.bgField)
                            .liquidPress(pressedScale = 0.9f) { helpOpen = !helpOpen },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = "?",
                            color = if (helpOpen) c.accent else c.label2,
                            style = TextStyle(
                                fontSize = 11.sp,
                                lineHeight = 12.sp,
                                fontWeight = FontWeight.SemiBold,
                                platformStyle = PlatformTextStyle(includeFontPadding = false),
                            ),
                        )
                    }
                }
                Text(
                    text = desc,
                    color = descColor,
                    fontSize = 12.sp,
                    lineHeight = 16.5.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }

            Spacer(Modifier.width(10.dp))

            Row(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                when {
                    state.op == com.rc.android.model.EasyTierOp.Installing ->
                        PillButton(if (en) "Installing…" else "安装中…", enabled = false, onClick = {})
                    state.op == com.rc.android.model.EasyTierOp.Uninstalling ->
                        PillButton(if (en) "Removing…" else "卸载中…", enabled = false, onClick = {})
                    !state.installed ->
                        PillButton(
                            text = if (state.error != null) (if (en) "Retry" else "重试") else (if (en) "Install" else "安装"),
                            primary = true,
                            onClick = { install(true) },
                        )
                    else -> {
                        PillButton(
                            text = if (open) (if (en) "Hide" else "收起") else (if (en) "Expand" else "展开"),
                            onClick = { open = !open },
                        )
                        SettingsSwitch(
                            checked = state.enabled,
                            onCheckedChange = { enable ->
                                if (enable && (name.trim().isEmpty() || secret.isEmpty())) {
                                    open = true
                                    formError = if (en) {
                                        "Enter room name and password, then tap Save."
                                    } else {
                                        "请先填写房间名和密码，再点击保存并应用"
                                    }
                                } else {
                                    val ok = save(buildRoom(), enable)
                                    formError = if (ok) null else if (en) {
                                        "Invalid room name, password, or peer address."
                                    } else {
                                        "房间名、密码或高级节点地址无效"
                                    }
                                }
                            },
                        )
                    }
                }
            }
        }

        AnimatedVisibility(
            visible = helpOpen,
            enter = expandVertically(tween(200)) + fadeIn(tween(160)),
            exit = shrinkVertically(tween(180)) + fadeOut(tween(120)),
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(c.bgGroupedMuted),
            ) {
                HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        text = if (en) {
                            "Enables:\n· Automatic cross-network discovery via shared room credentials\n· Direct hole-punching first, with public or self-hosted peer fallback"
                        } else {
                            "安装后支持：\n· 通过相同房间名和密码自动发现并互联跨网设备\n· 优先直连打洞，不通时经由公共或自建节点转发"
                        },
                        color = c.label2,
                        fontSize = 12.sp,
                        lineHeight = 18.sp,
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Text(
                            text = if (en) "Optional if you don't need it" else "如无需要，可不安装",
                            color = c.label3,
                            fontSize = 11.5.sp,
                        )
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                text = "GitHub ↗",
                                color = c.accent,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium,
                                modifier = Modifier.liquidPress(pressedScale = 0.94f) { openRepo() },
                            )
                            Text(
                                text = if (en) "Hide" else "收起",
                                color = c.label2,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium,
                                modifier = Modifier.liquidPress(pressedScale = 0.94f) { helpOpen = false },
                            )
                        }
                    }
                }
            }
        }

        AnimatedVisibility(
            visible = state.installed && open,
            enter = expandVertically(tween(220)) + fadeIn(tween(160)),
            exit = shrinkVertically(tween(180)) + fadeOut(tween(120)),
        ) {
            Column(modifier = Modifier.fillMaxWidth()) {
                HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                PluginInputRow(
                    label = if (en) "Room name" else "房间名",
                    value = name,
                    placeholder = if (en) "Enter room name" else "输入房间名",
                    onValueChange = { name = it; formError = null },
                )
                HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                PluginInputRow(
                    label = if (en) "Password" else "房间密码",
                    value = secret,
                    placeholder = if (en) "Enter room password" else "输入房间密码",
                    onValueChange = { secret = it; formError = null },
                    isPassword = !showPassword,
                    trailingText = if (showPassword) (if (en) "Hide" else "隐藏") else (if (en) "Show" else "显示"),
                    onTrailingClick = { showPassword = !showPassword },
                )

                if (formError != null) {
                    Text(
                        text = formError!!,
                        color = c.redText,
                        fontSize = 12.sp,
                        lineHeight = 16.sp,
                        modifier = Modifier.padding(start = 16.dp, end = 16.dp, bottom = 8.dp),
                    )
                }

                HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        PillButton(
                            text = if (en) "Advanced" else "高级",
                            chevronExpanded = advanced,
                            onClick = { advanced = !advanced },
                        )
                        PillButton(
                            text = if (en) "Uninstall" else "卸载",
                            danger = true,
                            enabled = !state.busy,
                            onClick = {
                                focus.clearFocus()
                                install(false)
                            },
                        )
                    }
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        AnimatedVisibility(visible = showSaved, enter = fadeIn(tween(120)), exit = fadeOut(tween(300))) {
                            Text(
                                text = if (en) "Saved" else "已保存",
                                color = c.greenText,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.SemiBold,
                            )
                        }
                        PillButton(
                            text = if (en) "Save" else "保存并应用",
                            primary = true,
                            enabled = !state.busy,
                            onClick = {
                                focus.clearFocus()
                                val ok = save(buildRoom(), state.enabled)
                                if (ok) {
                                    formError = null
                                    savedTick++
                                } else {
                                    formError = if (en) {
                                        "Enter room name and password (and valid peers in Advanced)."
                                    } else {
                                        "请填写房间名和密码（高级设置中的节点地址需有效）"
                                    }
                                }
                            },
                        )
                    }
                }

                AnimatedVisibility(
                    visible = advanced,
                    enter = expandVertically(tween(200)) + fadeIn(tween(160)),
                    exit = shrinkVertically(tween(180)) + fadeOut(tween(120)),
                ) {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(c.bgGroupedMuted),
                    ) {
                        HairlineDivider(modifier = Modifier.padding(start = 16.dp))
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 16.dp, vertical = 12.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.SpaceBetween,
                            ) {
                                Text(
                                    text = if (en) "Public peers" else "公共节点（多选）",
                                    color = c.label2,
                                    fontSize = 12.sp,
                                )
                                Text(
                                    text = if (en) "Reset" else "恢复默认",
                                    color = c.accent,
                                    fontSize = 12.sp,
                                    fontWeight = FontWeight.Medium,
                                    modifier = Modifier.liquidPress(pressedScale = 0.94f) {
                                        selectedPublic = com.rc.android.state.EASYTIER_PUBLIC_PEERS.map { it.url }.toSet()
                                        customPeers = ""
                                        formError = null
                                    },
                                )
                            }
                            FlowRow(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                verticalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                com.rc.android.state.EASYTIER_PUBLIC_PEERS.forEach { preset ->
                                    val on = preset.url in selectedPublic
                                    val bg = if (on) c.accent.copy(alpha = 0.16f) else c.bgField
                                    val stroke = if (on) {
                                        c.accent.copy(alpha = 0.55f)
                                    } else if (c.isDark) {
                                        Color(0x26FFFFFF)
                                    } else {
                                        Color(0x1A000000)
                                    }
                                    val fg = if (on) c.accent else c.label2
                                    Box(
                                        modifier = Modifier
                                            .clip(RoundedCornerShape(50))
                                            .background(bg)
                                            .border(0.75.dp, stroke, RoundedCornerShape(50))
                                            .liquidPress(pressedScale = 0.95f) {
                                                selectedPublic = if (on) {
                                                    selectedPublic - preset.url
                                                } else {
                                                    selectedPublic + preset.url
                                                }
                                                formError = null
                                            }
                                            .padding(horizontal = 11.dp, vertical = 6.dp),
                                    ) {
                                        Text(
                                            text = if (en) preset.labelEn else preset.labelZh,
                                            color = fg,
                                            fontSize = 12.sp,
                                            fontWeight = if (on) FontWeight.SemiBold else FontWeight.Medium,
                                            maxLines = 1,
                                        )
                                    }
                                }
                            }
                            Text(
                                text = if (en) {
                                    "Custom peers (optional, one per line or space-separated)"
                                } else {
                                    "自定义节点（可选，每行或空格分隔）"
                                },
                                color = c.label2,
                                fontSize = 12.sp,
                            )
                            Box(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(12.dp))
                                    .background(c.bgField)
                                    .padding(horizontal = 12.dp, vertical = 10.dp),
                            ) {
                                if (customPeers.isEmpty()) {
                                    Text(
                                        text = "tcp://your-node.example:11010",
                                        color = c.label3,
                                        fontSize = 12.5.sp,
                                        fontFamily = FontFamily.Monospace,
                                    )
                                }
                                BasicTextField(
                                    value = customPeers,
                                    onValueChange = { customPeers = it; formError = null },
                                    textStyle = TextStyle(
                                        color = c.label,
                                        fontSize = 12.5.sp,
                                        lineHeight = 18.sp,
                                        fontFamily = FontFamily.Monospace,
                                    ),
                                    cursorBrush = SolidColor(c.accent),
                                    modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
                                )
                            }
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.SpaceBetween,
                            ) {
                                PillButton(
                                    text = if (en) "Scan room QR" else "扫码同步房间",
                                    enabled = !state.busy,
                                    onClick = scan,
                                )
                                Text(
                                    text = "GitHub ↗",
                                    color = c.accent,
                                    fontSize = 12.sp,
                                    fontWeight = FontWeight.Medium,
                                    modifier = Modifier.liquidPress(pressedScale = 0.94f) { openRepo() },
                                )
                            }
                            Text(
                                text = if (en) {
                                    "Allow loopback traffic to bypass your proxy. Restart the app after reinstalling the plugin."
                                } else {
                                    "请让回环流量绕过代理。卸载后重新安装插件需重启应用生效。"
                                },
                                color = c.label3,
                                fontSize = 11.5.sp,
                                lineHeight = 16.sp,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PluginInputRow(
    label: String,
    value: String,
    placeholder: String,
    onValueChange: (String) -> Unit,
    isPassword: Boolean = false,
    trailingText: String? = null,
    onTrailingClick: (() -> Unit)? = null,
) {
    val c = RcThemeColors.current
    val focus = LocalFocusManager.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 50.dp)
            .padding(horizontal = 16.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = label,
            color = c.label,
            fontSize = 14.5.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.widthIn(min = 76.dp),
        )
        Spacer(Modifier.width(10.dp))
        Box(modifier = Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
            if (value.isEmpty()) {
                Text(
                    text = placeholder,
                    color = c.label3,
                    fontSize = 14.5.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    textAlign = TextAlign.End,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            BasicTextField(
                value = value,
                onValueChange = { onValueChange(it.replace("\n", "")) },
                singleLine = true,
                textStyle = TextStyle(color = c.label, fontSize = 14.5.sp, textAlign = TextAlign.End),
                cursorBrush = SolidColor(c.accent),
                visualTransformation = if (isPassword) PasswordVisualTransformation() else VisualTransformation.None,
                keyboardOptions = KeyboardOptions(
                    keyboardType = if (isPassword) KeyboardType.Password else KeyboardType.Text,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        if (trailingText != null && onTrailingClick != null) {
            Spacer(Modifier.width(10.dp))
            Text(
                text = trailingText,
                color = c.label2,
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium,
                modifier = Modifier.liquidPress(pressedScale = 0.92f, onClick = onTrailingClick),
            )
        }
    }
}

@Composable
private fun SettingsSwitch(
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val c = RcThemeColors.current
    val trackW = 44.dp
    val trackH = 26.dp
    val pad = 2.dp
    val knob = 22.dp
    val trackColor by animateColorAsState(
        targetValue = if (checked) c.green else c.segTrack,
        animationSpec = tween(200),
        label = "settingsSwitchTrack",
    )
    val knobX by animateDpAsState(
        targetValue = if (checked) trackW - pad * 2 - knob else 0.dp,
        animationSpec = spring(dampingRatio = 0.72f, stiffness = 460f),
        label = "settingsSwitchKnob",
    )
    Box(
        modifier = modifier
            .size(width = trackW, height = trackH)
            .clip(CircleShape)
            .background(trackColor)
            .liquidPress(pressedScale = 0.95f) { onCheckedChange(!checked) }
            .padding(pad),
    ) {
        Box(
            modifier = Modifier
                .offset(x = knobX)
                .size(knob)
                .shadow(2.dp, CircleShape)
                .clip(CircleShape)
                .background(Color.White),
        )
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
private fun PillButton(
    text: String,
    primary: Boolean = false,
    danger: Boolean = false,
    enabled: Boolean = true,
    chevronExpanded: Boolean? = null,
    onClick: () -> Unit,
) {
    val c = RcThemeColors.current
    val shape = RoundedCornerShape(999.dp)
    val contentColor = when {
        primary -> c.onPrimary
        danger -> if (enabled) c.redText else c.label3
        enabled -> c.label
        else -> c.label3
    }
    Box(
        modifier = Modifier
            .clip(shape)
            .then(
                when {
                    primary -> Modifier.background(Brush.verticalGradient(listOf(c.primaryTop, c.primaryBottom)))
                    danger -> Modifier.background(c.redTint)
                    else -> Modifier.background(c.bgField)
                },
            )
            .liquidPress(enabled = enabled, pressedScale = 0.94f, onClick = onClick)
            .padding(
                start = 13.dp,
                end = if (chevronExpanded != null) 10.dp else 13.dp,
                top = 6.dp,
                bottom = 6.dp,
            ),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(
                text = text,
                color = contentColor,
                style = TextStyle(
                    fontSize = 12.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    platformStyle = PlatformTextStyle(includeFontPadding = false),
                ),
                maxLines = 1,
            )
            if (chevronExpanded != null) {
                PillChevronIcon(
                    expanded = chevronExpanded,
                    tint = contentColor.copy(alpha = 0.72f),
                )
            }
        }
    }
}

@Composable
private fun PillChevronIcon(
    expanded: Boolean,
    tint: Color,
    modifier: Modifier = Modifier,
) {
    val rotation by animateFloatAsState(
        targetValue = if (expanded) 180f else 0f,
        animationSpec = tween(200),
        label = "pillChevron",
    )
    Canvas(
        modifier = modifier
            .size(11.dp)
            .graphicsLayer { rotationZ = rotation },
    ) {
        val stroke = Stroke(
            width = 1.6.dp.toPx(),
            cap = StrokeCap.Round,
            join = StrokeJoin.Round,
        )
        val path = Path().apply {
            moveTo(size.width * 0.18f, size.height * 0.35f)
            lineTo(size.width * 0.50f, size.height * 0.67f)
            lineTo(size.width * 0.82f, size.height * 0.35f)
        }
        drawPath(path = path, color = tint, style = stroke)
    }
}
