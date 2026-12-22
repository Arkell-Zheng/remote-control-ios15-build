import { TouchMode } from '../model/Models';
import type { WindowEnvStore } from '../state/WindowEnvStore';
import { windowEnv } from '../state/WindowEnvStore';
import { stringsFor } from './AppStrings';
import { RcSymbols } from './DesignSystem';

@ComponentV2
export struct MacNoDisplayHintContent {
  @Param compact: boolean = false;
  private env: WindowEnvStore = windowEnv;

  build() {
    Column({ space: this.compact ? 8 : 12 }) {
      SymbolGlyph(RcSymbols.DISPLAY)
        .fontSize(this.compact ? 26 : 34)
        .fontColor(['#CCFFFFFF'])
        .accessibilityLevel('no')
      Text(stringsFor(this.env.effectiveLang).vdNoDisplayTitle)
        .fontColor(Color.White)
        .fontSize(this.compact ? 13 : 15)
        .fontWeight(FontWeight.Medium)
        .textAlign(TextAlign.Center)
      Text(stringsFor(this.env.effectiveLang).vdNoDisplayMacHint)
        .fontColor('#99FFFFFF')
        .fontSize(12)
        .textAlign(TextAlign.Center)
    }
    .alignItems(HorizontalAlign.Center)
    .padding({ left: 20, right: 20 })
  }
}

export interface GuideRowItem {
  action: string;
  detail: string;
}

export interface GuideSection {
  title: string;
  icon: Resource;
  badge?: string;
  items: GuideRowItem[];
}

function row(action: string, detail: string): GuideRowItem {
  return { action: action, detail: detail };
}

export function macGuideSections(activeMode: TouchMode, isEn: boolean): GuideSection[] {
  const active: string = isEn ? 'Active' : '当前';
  const scroll: GuideRowItem = isEn ?
    row("Swipe two fingers together", "Scroll the remote page, or use the wheel at the bottom right") :
    row("双指同向滑", "滚动远端页面，也可用右下角轮盘");
  const zoom: GuideRowItem = isEn ?
    row("Pinch or spread", "Zoom the local view. Keep both fingers down and drag to pan") :
    row("双指张合", "缩放本地画面，捏住不松手可平移");
  const threeFinger: GuideRowItem = isEn ?
    row("3 or 4-finger tap", "Open keyboard bar and system keyboard") :
    row("三指 / 四指轻点", "展开键盘工具栏并弹出系统键盘");
  const direct: GuideSection = {
    title: isEn ? 'Direct Touch' : '直触模式',
    icon: RcSymbols.TOUCHPAD,
    badge: activeMode === TouchMode.Direct ? active : undefined,
    items: isEn ? [
      row("Single tap", "Instant left-click; tap twice to double-click"),
      row("One-finger swipe", "After zooming in, drag to pan without moving files"),
      row("Hold 0.3s", "Release in place for right-click, or drag out for left-drag & text selection"),
      row("Two-finger tap", "Right-click"),
      scroll,
      zoom,
      threeFinger,
    ] : [
      row("单指轻点", "即时左键单击，连点即原生双击"),
      row("单指滑动", "放大后可拖动画布，不会误拖文件"),
      row("按住 0.3 秒", "震动后原地松手右键，拖走切蓝环左键划选或拖拽"),
      row("双指轻点", "点击右键"),
      scroll,
      zoom,
      threeFinger,
    ],
  };
  const trackpad: GuideSection = {
    title: isEn ? 'Trackpad Mode' : '触控板模式',
    icon: RcSymbols.TOUCHPAD,
    badge: activeMode === TouchMode.Trackpad ? active : undefined,
    items: isEn ? [
      row("Move & tap", "Slide to move cursor; single tap for left-click"),
      row("Double-tap & drag", "Double-tap and hold to lock left button for dragging or text selection"),
      row("2-finger tap / hold", "2-finger tap or hold-and-release for right-click"),
      scroll,
      zoom,
      threeFinger,
    ] : [
      row("单指滑动 / 轻点", "移动远程光标，轻点即左键单击"),
      row("双击并拖拽", "双击按住不放锁定左键，拖动窗口、文件或划选文字"),
      row("双指轻点 / 长按松手", "呼出右键菜单"),
      scroll,
      zoom,
      threeFinger,
    ],
  };
  const mouse: GuideSection = {
    title: isEn ? 'External Mouse & Game Mode' : '外接键鼠与游戏鼠标',
    icon: $r('sys.symbol.mouse'),
    items: isEn ? [
      row("Auto by default", "Most 3D games switch automatically; menus restore the cursor"),
      row("Camera won't turn", "Enable Game mouse in Control Center (⋯) or press Ctrl+Alt+Shift+G"),
      row("Esc & force release", "Tap Esc to send to the game; hold Esc 1s to release the mouse"),
    ] : [
      row("默认全自动", "大部分 3D 游戏自动切视角，按 M / Esc 开菜单自动恢复指针"),
      row("视角转不动", "在控制中心（⋯）点「游戏鼠标」或按 Ctrl+Alt+Shift+G 手动开启"),
      row("短按 / 长按 Esc", "短按 Esc 直接发给电脑游戏；长按 Esc 1 秒强制释放鼠标"),
    ],
  };
  const hub: GuideSection = {
    title: isEn ? 'Hub, Capsule & Keyboard' : '导播台、悬浮胶囊与键盘',
    icon: RcSymbols.KEYBOARD,
    items: isEn ? [
      row("Fling window to display", "In Hub, long-press any window card and drag it into a top display to move it"),
      row("Floating capsule", "Switches Touch/Trackpad, Keyboard, Rotate & Control Center; drag to snap edges"),
      row("Dual input & 6-dot grip", "Draft edits multiline text; Aa streams live; drag right 6-dot grip to move bar"),
      row("Custom keys & width", "Landscape bar defaults to 80% width; reorder keys & live-preview width in Control Center"),
    ] : [
      row("甩卡片投屏", "导播台首页长按窗口卡片，直接拖进顶部显示器即可把窗口移过去"),
      row("悬浮胶囊", "切触控模式、开键盘、旋转、进控制中心；长按拖动可贴边停靠"),
      row("双输入与 6 点把手", "草稿框多行编辑再发；Aa 实时直输；拖最右侧 6 点把手移动键盘条"),
      row("自定义键位与宽度", "横屏默认 80% 宽度，在控制中心可排快捷键并 1:1 实时预览宽度"),
    ],
  };
  const keys: GuideSection = {
    title: isEn ? 'Mac Keys' : 'Mac 按键对应',
    icon: RcSymbols.KEYBOARD,
    items: isEn ? [
      row("⌘ Command", "A hardware keyboard's Ctrl is ⌘: Ctrl+C sends ⌘C (copy), Ctrl+Space ⌘Space (Spotlight)"),
      row("⌃ Control · ⌥ Option", "Win is ⌃ and Alt is ⌥: Win+↑ sends ⌃↑ (Mission Control)"),
      row("delete ⌫ · ⌦", "Backspace is delete ⌫; Delete is forward delete ⌦"),
      row("Keyboard & shortcut bar", "Use the Mac layout and Mac shortcuts; customize the bar in Control Center"),
    ] : [
      row("⌘ Command", "外接键盘的 Ctrl 即 ⌘：Ctrl+C 发出 ⌘C 复制，Ctrl+空格 发出 ⌘Space 聚焦搜索"),
      row("⌃ Control · ⌥ Option", "Win 键即 ⌃，Alt 键即 ⌥：Win+↑ 发出 ⌃↑ 调度中心"),
      row("delete ⌫ · ⌦", "退格键即 delete ⌫，Delete 键即向前删除 ⌦"),
      row("全键盘与快捷键栏", "已换成 Mac 布局和 Mac 快捷键，可在控制中心自定义键盘条"),
    ],
  };
  return activeMode === TouchMode.Direct ? [direct, trackpad, mouse, hub, keys] : [trackpad, direct, mouse, hub, keys];
}
