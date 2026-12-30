package dev.e2e.android;

import android.graphics.Rect;
import android.os.IBinder;
import android.os.IInterface;
import android.os.ParcelFileDescriptor;
import android.view.accessibility.AccessibilityEvent;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * The toast on the screen. Its window takes no touches, so Android leaves it out of the windows of an accessibility service,
 * and no node of it can be fetched. What a service gets is one event as the toast comes up, with its text, which is what
 * TalkBack reads out. Nothing says when it goes, so the window manager is asked whether its window is still there.
 */
final class Toasts {
  /** The class of the event: `android.widget.Toast`, or `android.widget.Toast$TN` before Android 11. */
  private static final String TOAST = "android.widget.Toast";
  /** The start of what the window manager says of each window. */
  private static final Pattern WINDOW = Pattern.compile("(?m)^ *Window #\\d+ ");
  /** The type of a toast window, which Android wrote as a number before it had the name. */
  private static final Pattern TOAST_WINDOW = Pattern.compile("\\bty=(?:TOAST|2005)\\b");
  private static final Pattern FRAME = Pattern.compile("(?<![A-Za-z])(?:mFrame|frame)=\\[(-?\\d+),(-?\\d+)]\\[(-?\\d+),(-?\\d+)]");

  /** A toast as it came up. */
  static final class Toast {
    final List<String> texts;
    final CharSequence owner;
    /** Stays the same while this toast is up, and differs from the next one's. */
    final int id;
    /** Where the window is. Empty when the window manager did not say. */
    Rect frame = new Rect();

    Toast(List<String> texts, CharSequence owner, int id) {
      this.texts = texts;
      this.owner = owner;
      this.id = id;
    }
  }

  private Toast last;

  /** Takes note of a toast that comes up. Android shows one at a time, so it takes the place of the one before. */
  synchronized void announced(AccessibilityEvent event) {
    CharSequence type = event.getClassName();
    if (type == null || !type.toString().startsWith(TOAST)) return;
    List<String> texts = new ArrayList<>();
    for (CharSequence text : event.getText()) if (text != null && text.length() > 0) texts.add(text.toString());
    last = texts.isEmpty() ? null : new Toast(texts, event.getPackageName(), 31 * texts.hashCode() + (int) event.getEventTime());
  }

  /**
   * The toast that is on the screen, or null. One whose window is gone is forgotten, so that nothing is asked until the next.
   * So is one the window manager would not tell of, since nothing else says how long it stays.
   */
  synchronized Toast shown() {
    if (last == null) return null;
    boolean up = false;
    try {
      for (String window : WINDOW.split(windows())) {
        int end = window.indexOf("\n\n");
        String own = end < 0 ? window : window.substring(0, end);
        if (!TOAST_WINDOW.matcher(own).find()) continue;
        up = true;
        // The window is there a frame before it has anything to show.
        if (own.contains("isVisible=false") || own.contains("mHasSurface=false")) continue;
        Matcher frame = FRAME.matcher(own);
        if (frame.find()) last.frame = new Rect(number(frame, 1), number(frame, 2), number(frame, 3), number(frame, 4));
        return last;
      }
    } catch (Exception | LinkageError unknown) {
      up = false;
    }
    if (!up) last = null;
    return null;
  }

  private static int number(Matcher match, int group) {
    return Integer.parseInt(match.group(group));
  }

  /** What `dumpsys window Toast` prints: the windows with `Toast` in their name. It takes the permission to dump, which the shell has. */
  private static String windows() throws Exception {
    IBinder manager = ((IInterface) Screen.windowManager()).asBinder();
    ParcelFileDescriptor[] pipe = ParcelFileDescriptor.createPipe();
    try (InputStream in = new ParcelFileDescriptor.AutoCloseInputStream(pipe[0])) {
      try (ParcelFileDescriptor out = pipe[1]) {
        manager.dumpAsync(out.getFileDescriptor(), new String[] {"Toast"});
      }
      ByteArrayOutputStream text = new ByteArrayOutputStream(1 << 14);
      byte[] chunk = new byte[1 << 13];
      for (int count; (count = in.read(chunk)) > 0; ) text.write(chunk, 0, count);
      return text.toString("UTF-8");
    }
  }
}
