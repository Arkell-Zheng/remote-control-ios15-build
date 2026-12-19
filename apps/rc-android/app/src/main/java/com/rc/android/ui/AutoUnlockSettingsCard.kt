package com.rc.android.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rc.android.model.DeviceItem
import com.rc.android.state.UnlockVaultMeta

@Composable
internal fun AutoUnlockPluginSettings(
    devices: List<DeviceItem>,
    vaultMeta: Map<String, UnlockVaultMeta>,
    onSave: (hostId: String, secret: String, isPin: Boolean, auto: Boolean) -> Boolean,
    onSetAuto: (hostId: String, auto: Boolean) -> Unit,
    onClear: (hostId: String) -> Unit,
) {
    val c = LocalRcColors.current
    val s = RcL10n.current
    val en = s.isEn
    var expanded by remember { mutableStateOf(false) }
    var editingId by remember { mutableStateOf<String?>(null) }
    var secretInput by remember { mutableStateOf("") }
    var isPinInput by remember { mutableStateOf(true) }
    var autoInput by remember { mutableStateOf(true) }

    val targetDevices = remember(devices) {
        devices.filter { it.remembered && it.form != "phone" && it.form != "tablet" }
    }
    val savedCount = vaultMeta.size
    val badgeText = if (savedCount > 0) {
        if (en) "$savedCount saved" else "已保存 $savedCount 台"
    } else {
        if (en) "Off" else "未配置"
    }
    val desc = if (savedCount > 0) {
        if (en) "Auto-unlock locked Windows PCs on connect" else "连入已锁屏的 Windows 电脑时自动解锁"
    } else {
        if (en) "Local Keystore encrypted PIN/password auto-unlock" else "本地 Keystore 加密存储 PIN/密码，连入自动解锁"
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(c.bgCard)
            .border(1.dp, c.separator, RoundedCornerShape(14.dp)),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clickable { expanded = !expanded }
                .padding(horizontal = 16.dp, vertical = 13.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                modifier = Modifier
                    .size(34.dp)
                    .clip(RoundedCornerShape(9.dp))
                    .background(c.accentTint),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = Icons.Rounded.Lock,
                    contentDescription = null,
                    tint = c.accent,
                    modifier = Modifier.size(18.dp),
                )
            }
            Spacer(Modifier.width(12.dp))
            Column(modifier = Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        text = if (en) "Auto-Unlock" else "自动解锁",
                        color = c.label,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(6.dp))
                            .background(if (savedCount > 0) c.green.copy(alpha = 0.14f) else c.bgField)
                            .padding(horizontal = 7.dp, vertical = 2.dp),
                    ) {
                        Text(
                            text = badgeText,
                            color = if (savedCount > 0) c.greenText else c.label2,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.Medium,
                        )
                    }
                }
                Spacer(Modifier.height(2.dp))
                Text(
                    text = desc,
                    color = c.label2,
                    fontSize = 12.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Icon(
                imageVector = if (expanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                contentDescription = null,
                tint = c.label2,
                modifier = Modifier.size(20.dp),
            )
        }

        AnimatedVisibility(
            visible = expanded,
            enter = expandVertically() + fadeIn(),
            exit = shrinkVertically() + fadeOut(),
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp)
                    .padding(bottom = 14.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                HorizontalDivider(color = c.separator)
                Text(
                    text = if (en) {
                        "Credentials stay encrypted in Android Keystore on this phone only. Enable \"Auto-Unlock\" on the Windows host (requires background service)."
                    } else {
                        "凭据仅通过 Android Keystore 加密保存在本机，绝不上传。被控端需开启后台服务与「允许远程自动解锁」。"
                    },
                    color = c.label3,
                    fontSize = 11.5.sp,
                    lineHeight = 16.sp,
                )

                if (targetDevices.isEmpty()) {
                    Text(
                        text = if (en) "No paired computers yet" else "暂无已配对的电脑设备",
                        color = c.label2,
                        fontSize = 13.sp,
                    )
                } else {
                    targetDevices.forEach { dev ->
                        val meta = vaultMeta[dev.id]
                        val isEditing = editingId == dev.id
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(10.dp))
                                .background(c.bgField)
                                .padding(horizontal = 12.dp, vertical = 10.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(
                                        text = dev.name,
                                        color = c.label,
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.Medium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    val sub = if (meta != null) {
                                        val kind = if (meta.isPin) "PIN" else if (en) "Password" else "密码"
                                        val mode = if (meta.auto) {
                                            if (en) "Auto on connect" else "连入自动解锁"
                                        } else {
                                            if (en) "Manual only" else "仅手动一键解锁"
                                        }
                                        "$kind · $mode"
                                    } else {
                                        if (en) "No credential saved" else "未设置解锁凭据"
                                    }
                                    Text(text = sub, color = c.label2, fontSize = 11.5.sp)
                                }
                                if (meta != null) {
                                    Switch(
                                        checked = meta.auto,
                                        onCheckedChange = { onSetAuto(dev.id, it) },
                                    )
                                    Spacer(Modifier.width(6.dp))
                                }
                                Text(
                                    text = when {
                                        isEditing -> if (en) "Cancel" else "取消"
                                        meta != null -> if (en) "Edit" else "修改"
                                        else -> if (en) "Set" else "设置"
                                    },
                                    color = c.accent,
                                    fontSize = 13.sp,
                                    fontWeight = FontWeight.Medium,
                                    modifier = Modifier
                                        .clip(RoundedCornerShape(6.dp))
                                        .clickable {
                                            secretInput = ""
                                            if (isEditing) {
                                                editingId = null
                                            } else {
                                                editingId = dev.id
                                                isPinInput = meta?.isPin ?: true
                                                autoInput = meta?.auto ?: true
                                            }
                                        }
                                        .padding(horizontal = 8.dp, vertical = 4.dp),
                                )
                            }

                            if (isEditing) {
                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    listOf(true to "PIN", false to (if (en) "Password" else "密码")).forEach { (pinFlag, label) ->
                                        val selected = isPinInput == pinFlag
                                        Box(
                                            modifier = Modifier
                                                .clip(RoundedCornerShape(8.dp))
                                                .background(if (selected) c.accentTint else c.bgCard)
                                                .border(
                                                    1.dp,
                                                    if (selected) c.accent else c.separator,
                                                    RoundedCornerShape(8.dp),
                                                )
                                                .clickable { isPinInput = pinFlag }
                                                .padding(horizontal = 10.dp, vertical = 5.dp),
                                        ) {
                                            Text(
                                                text = label,
                                                color = if (selected) c.accent else c.label2,
                                                fontSize = 12.sp,
                                                fontWeight = FontWeight.Medium,
                                            )
                                        }
                                    }
                                }
                                Box(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clip(RoundedCornerShape(8.dp))
                                        .background(c.bgCard)
                                        .border(1.dp, c.separator, RoundedCornerShape(8.dp))
                                        .padding(horizontal = 10.dp, vertical = 9.dp),
                                ) {
                                    if (secretInput.isEmpty()) {
                                        Text(
                                            text = if (isPinInput) {
                                                if (en) "Enter Windows Hello PIN" else "输入 Windows Hello PIN"
                                            } else {
                                                if (en) "Enter Windows password" else "输入 Windows 登录密码"
                                            },
                                            color = c.label3,
                                            fontSize = 13.sp,
                                        )
                                    }
                                    BasicTextField(
                                        value = secretInput,
                                        onValueChange = { secretInput = it },
                                        singleLine = true,
                                        visualTransformation = PasswordVisualTransformation(),
                                        keyboardOptions = KeyboardOptions(
                                            keyboardType = if (isPinInput) KeyboardType.NumberPassword else KeyboardType.Password,
                                        ),
                                        textStyle = TextStyle(color = c.label, fontSize = 13.5.sp),
                                        cursorBrush = SolidColor(c.accent),
                                        modifier = Modifier.fillMaxWidth(),
                                    )
                                }
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                ) {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        Text(
                                            text = if (en) "Auto-unlock on connect" else "连入自动解锁",
                                            color = c.label2,
                                            fontSize = 12.5.sp,
                                        )
                                        Switch(
                                            checked = autoInput,
                                            onCheckedChange = { autoInput = it },
                                        )
                                    }
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        if (meta != null) {
                                            Text(
                                                text = if (en) "Clear" else "清除",
                                                color = c.redText,
                                                fontSize = 13.sp,
                                                fontWeight = FontWeight.Medium,
                                                modifier = Modifier
                                                    .clip(RoundedCornerShape(8.dp))
                                                    .clickable {
                                                        secretInput = ""
                                                        editingId = null
                                                        onClear(dev.id)
                                                    }
                                                    .padding(horizontal = 8.dp, vertical = 6.dp),
                                            )
                                        }
                                        val canSave = secretInput.isNotEmpty()
                                        Box(
                                            modifier = Modifier
                                                .clip(RoundedCornerShape(8.dp))
                                                .background(if (canSave) c.accent else c.bgCard)
                                                .clickable(enabled = canSave) {
                                                    val ok = onSave(dev.id, secretInput, isPinInput, autoInput)
                                                    secretInput = ""
                                                    if (ok) editingId = null
                                                }
                                                .padding(horizontal = 12.dp, vertical = 6.dp),
                                        ) {
                                            Text(
                                                text = if (en) "Save" else "保存",
                                                color = if (canSave) c.onPrimary else c.label3,
                                                fontSize = 13.sp,
                                                fontWeight = FontWeight.SemiBold,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
