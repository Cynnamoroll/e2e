package dev.e2e.android;

import android.app.UiAutomation;
import android.graphics.Rect;
import android.graphics.Region;
import android.os.Build;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction;
import android.view.accessibility.AccessibilityWindowInfo;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.Future;

/** The accessibility tree of every window. `src/android/tree.rs` gives it its meaning. */
final class Tree {
  static final int CLICKABLE = 1, ENABLED = 1 << 1, FOCUSED = 1 << 2, CHECKABLE = 1 << 3, CHECKED = 1 << 4, SELECTED = 1 << 5, PASSWORD = 1 << 6;
  static final int EDITABLE = 1 << 7, VISIBLE = 1 << 8, SCROLLABLE = 1 << 9, LONG_CLICKABLE = 1 << 10, HEADING = 1 << 11, HINT_SHOWING = 1 << 12;
  static final int FOCUSABLE = 1 << 13, MORE_ABOVE = 1 << 14, MORE_BELOW = 1 << 15, PARTIAL = 1 << 16, EXTRAS = 1 << 17, MIXED = 1 << 18;
  static final int EXPANDED = 1 << 19, COLLAPSED = 1 << 20, RANGE = 1 << 21;

  private static final String ROLE_DESCRIPTION = "AccessibilityNodeInfo.roleDescription";
  /** Above the ids of the actions Android itself defines. */
  private static final int FIRST_APP_ACTION = 0x02000000;
  /** The first read after a launch or a connect can come before the window has content. */
  private static final long ROOT_MS = 500;
  /** Deeper than any layout, and shallow enough for the stack. */
  static final int DEEPEST = 256;
  private static final long CAPTURE_SECONDS = 10;
  /** No window of Android has an id below zero. */
  private static final int TOAST_WINDOW = -2;

  private final UiAutomation ui;
  private final Screen screen;
  private final Nodes nodes;

  Tree(UiAutomation ui, Screen screen, Nodes nodes) {
    this.ui = ui;
    this.screen = screen;
    this.nodes = nodes;
  }

  /** `forSnapshot` asks as well whether a window forbids captures, which takes a capture to tell. */
  void write(Writer reply, int maxDepth, int maxChildren, boolean forSnapshot) throws Exception {
    nodes.undisturbed(() -> {
      read(reply, maxDepth, maxChildren, forSnapshot);
      return null;
    });
  }

  private void read(Writer reply, int maxDepth, int maxChildren, boolean forSnapshot) throws Exception {
    long started = SystemClock.uptimeMillis();
    long deadline = started + ROOT_MS;
    List<AccessibilityWindowInfo> windows;
    List<AccessibilityNodeInfo> roots;
    while (true) {
      windows = nodes.windows();
      roots = nodes.roots(windows);
      boolean ready = false;
      for (int i = 0; i < roots.size(); i++) ready |= roots.get(i) != null && windows.get(i).isActive();
      if (ready || SystemClock.uptimeMillis() >= deadline) break;
      SystemClock.sleep(16);
    }
    // An app can protect a window that is already up, so this is asked each time. It takes 2 ms next to the tree.
    Future<Boolean> hidden = forSnapshot ? nodes.aside(screen::hidesContent) : null;
    Rect display = Device.displayBounds();
    int depth = maxDepth < 0 ? DEEPEST : Math.min(maxDepth, DEEPEST);
    List<Nodes.Branch> trees = nodes.trees(roots, depth, maxChildren < 0 ? Integer.MAX_VALUE : maxChildren);
    Device.display(reply);
    screen.statusBar(display.width(), display.height(), statusBar(windows, display));
    reply.number(screen.quietBefore(started)).number(screen.unseenBefore(started)).flag(hidden != null && Nodes.result(hidden, CAPTURE_SECONDS));
    Toasts.Toast toast = screen.toasts.shown();
    reply.out.writeShort(windows.size() + (toast == null ? 0 : 1));
    int front = 0;
    for (int i = 0; i < windows.size(); i++) {
      AccessibilityWindowInfo window = windows.get(i);
      Rect bounds = new Rect();
      window.getBoundsInScreen(bounds);
      front = Math.max(front, window.getLayer());
      reply.number(window.getId());
      reply.out.writeByte(window.getType());
      reply.flag(window.isActive()).number(window.getLayer());
      reply.rect(bounds).rect(touchable(window, bounds)).text(window.getTitle());
      Nodes.Branch tree = trees.get(i);
      reply.flag(tree != null);
      if (tree != null) node(reply, tree);
    }
    if (toast != null) toast(reply, toast, front + 1);
  }

  /**
   * A window for the toast, made up of what its event said: one text for each it read out, in the box of the window. It takes
   * no touches, so the box of what does is empty.
   */
  private static void toast(Writer reply, Toasts.Toast toast, int layer) throws Exception {
    reply.number(TOAST_WINDOW);
    reply.out.writeByte(AccessibilityWindowInfo.TYPE_SYSTEM);
    reply.flag(false).number(layer).rect(toast.frame).rect(new Rect()).text("Toast").flag(true);
    start(reply, ENABLED | VISIBLE, toast.id, toast.frame, 0, "android.widget.Toast", toast.owner, null, null, null, null);
    reply.out.writeShort(toast.texts.size());
    for (int i = 0; i < toast.texts.size(); i++) {
      String text = toast.texts.get(i);
      start(reply, ENABLED | VISIBLE, toast.id + 1 + i, toast.frame, i, "android.widget.TextView", toast.owner, null, text, null, null);
      reply.out.writeShort(0);
    }
  }

  /** What every node starts with. After it comes what its bits tell of, and then its children. */
  private static void start(
      Writer reply, int bits, int id, Rect bounds, int order, CharSequence type, CharSequence owner, CharSequence resource,
      CharSequence text, CharSequence description, CharSequence hint) throws Exception {
    reply.number(bits).number(id).rect(bounds);
    reply.out.writeShort(order);
    reply.text(type).text(owner).text(resource).text(text).text(description).text(hint);
  }

  /** The height of the status bar, or 0 when none is up. */
  private static int statusBar(List<AccessibilityWindowInfo> windows, Rect display) {
    for (AccessibilityWindowInfo window : windows) {
      Rect bounds = new Rect();
      window.getBoundsInScreen(bounds);
      boolean across = bounds.top == 0 && bounds.left == 0 && bounds.right == display.right && bounds.bottom < display.bottom / 10;
      if (window.getType() == AccessibilityWindowInfo.TYPE_SYSTEM && across) return bounds.bottom;
    }
    return 0;
  }

  private static Rect touchable(AccessibilityWindowInfo window, Rect bounds) {
    if (Build.VERSION.SDK_INT < 33) return bounds;
    Region region = new Region();
    window.getRegionInScreen(region);
    return region.getBounds();
  }

  boolean keyboardShown() throws Exception {
    Rect display = Device.displayBounds();
    for (AccessibilityWindowInfo window : nodes.windows()) {
      if (window.getType() != AccessibilityWindowInfo.TYPE_INPUT_METHOD) continue;
      Rect bounds = new Rect();
      window.getBoundsInScreen(bounds);
      if (Rect.intersects(display, touchable(window, bounds))) return true;
    }
    return false;
  }

  /** The package that owns the active window, or null. */
  String activePackage() {
    Nodes.dropCache(ui);
    AccessibilityNodeInfo root = ui.getRootInActiveWindow();
    Nodes.dropCache(ui);
    return root == null || root.getPackageName() == null ? null : root.getPackageName().toString();
  }

  private void node(Writer reply, Nodes.Branch branch) throws Exception {
    AccessibilityNodeInfo node = branch.node;
    int came = 0;
    for (Nodes.Branch child : branch.children) came += child == null ? 0 : 1;
    boolean password = node.isPassword();
    CharSequence role = node.getExtras().getCharSequence(ROLE_DESCRIPTION);
    // A switch says "On" there, which its checked state already tells.
    CharSequence state = Build.VERSION.SDK_INT >= 30 && !node.isCheckable() ? node.getStateDescription() : null;
    AccessibilityNodeInfo.RangeInfo range = node.getRangeInfo();
    List<CharSequence> actions = new ArrayList<>();
    int bits = bits(node, actions) | (came < node.getChildCount() ? PARTIAL : 0) | (range != null ? RANGE : 0);
    if (role != null || state != null || !actions.isEmpty()) bits |= EXTRAS;
    Rect bounds = new Rect();
    node.getBoundsInScreen(bounds);
    // A password never leaves the device, not even as the dots that give its length away.
    CharSequence text = password && !node.isShowingHintText() ? null : node.getText();
    // The id is made of the ids of the view, of what it draws itself, and of the window.
    start(
        reply, bits, node.hashCode(), bounds, node.getDrawingOrder(), node.getClassName(), node.getPackageName(),
        node.getViewIdResourceName(), text, node.getContentDescription(), node.getHintText());
    if ((bits & EXTRAS) != 0) {
      reply.text(role).text(state);
      reply.out.writeByte(Math.min(actions.size(), 255));
      for (int i = 0; i < Math.min(actions.size(), 255); i++) reply.text(actions.get(i));
    }
    if (range != null) {
      reply.out.writeFloat(range.getMin());
      reply.out.writeFloat(range.getMax());
      reply.out.writeFloat(range.getCurrent());
    }
    reply.out.writeShort(came);
    for (Nodes.Branch child : branch.children) if (child != null) node(reply, child);
  }

  /**
   * Whether what a control opens is open. Android 16 has a state for it, which few apps set yet. Before it, and still in React
   * Native and Compose, a control says so by the one action it offers of the two, and that is what TalkBack reads. A sheet that
   * is half open offers both, and says nothing by them.
   */
  private static int expansion(AccessibilityNodeInfo node, boolean expands, boolean collapses) {
    int state = Build.VERSION.SDK_INT >= 36 ? node.getExpandedState() : AccessibilityNodeInfo.EXPANDED_STATE_UNDEFINED;
    if (state != AccessibilityNodeInfo.EXPANDED_STATE_UNDEFINED) return state == AccessibilityNodeInfo.EXPANDED_STATE_COLLAPSED ? COLLAPSED : EXPANDED;
    if (expands == collapses) return 0;
    return expands ? COLLAPSED : EXPANDED;
  }

  private static int bits(AccessibilityNodeInfo node, List<CharSequence> actions) {
    int bits = 0;
    if (node.isClickable()) bits |= CLICKABLE;
    if (node.isEnabled()) bits |= ENABLED;
    if (node.isFocused()) bits |= FOCUSED;
    if (node.isCheckable()) bits |= CHECKABLE;
    if (node.isChecked()) bits |= CHECKED;
    if (Build.VERSION.SDK_INT >= 36 && node.getChecked() == AccessibilityNodeInfo.CHECKED_STATE_PARTIAL) bits |= MIXED;
    if (node.isSelected()) bits |= SELECTED;
    if (node.isPassword()) bits |= PASSWORD;
    if (node.isEditable()) bits |= EDITABLE;
    if (node.isVisibleToUser()) bits |= VISIBLE;
    if (node.isScrollable()) bits |= SCROLLABLE;
    if (node.isLongClickable()) bits |= LONG_CLICKABLE;
    if (Build.VERSION.SDK_INT >= 28 && node.isHeading()) bits |= HEADING;
    if (node.isShowingHintText()) bits |= HINT_SHOWING;
    if (node.isFocusable()) bits |= FOCUSABLE;
    boolean forward = false, backward = false, sideways = false, expands = false, collapses = false;
    for (AccessibilityAction action : node.getActionList()) {
      int id = action.getId();
      if (id == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) forward = true;
      else if (id == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD) backward = true;
      else if (id == AccessibilityNodeInfo.ACTION_EXPAND) expands = true;
      else if (id == AccessibilityNodeInfo.ACTION_COLLAPSE) collapses = true;
      else if (id == AccessibilityAction.ACTION_SCROLL_UP.getId()) bits |= MORE_ABOVE;
      else if (id == AccessibilityAction.ACTION_SCROLL_DOWN.getId()) bits |= MORE_BELOW;
      else if (id == AccessibilityAction.ACTION_SCROLL_LEFT.getId() || id == AccessibilityAction.ACTION_SCROLL_RIGHT.getId()) sideways = true;
      else if (id >= FIRST_APP_ACTION && action.getLabel() != null) actions.add(action.getLabel());
    }
    AccessibilityNodeInfo.CollectionInfo grid = node.getCollectionInfo();
    sideways |= grid != null && grid.getRowCount() == 1 && grid.getColumnCount() > 1;
    if (!sideways) bits |= (backward ? MORE_ABOVE : 0) | (forward ? MORE_BELOW : 0);
    return bits | expansion(node, expands, collapses);
  }
}
