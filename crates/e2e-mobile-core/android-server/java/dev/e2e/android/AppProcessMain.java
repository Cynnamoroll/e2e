package dev.e2e.android;

import android.app.UiAutomation;
import android.content.AttributionSource;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.ContextWrapper;
import android.net.LocalServerSocket;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Looper;
import android.os.Process;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;

/** Runs the server as the shell user under `app_process`, with a `UiAutomation` connected the way the `uiautomator` command does it. */
public final class AppProcessMain {
  private static final String SHELL = "com.android.shell";

  private AppProcessMain() {}

  public static void main(String[] args) {
    int code = 0;
    try {
      // The accessibility client makes a handler on the main looper: without one, the first event ends the process.
      Looper.prepareMainLooper();
      LocalServerSocket server = new LocalServerSocket(args[0]);
      holdWindowManager();
      Core core = new Core(connect(), new ShellHost());
      System.out.println("e2e-ready");
      System.out.flush();
      core.serve(server, () -> System.exit(1));
    } catch (Throwable failure) {
      failure.printStackTrace(System.out);
      code = 1;
    }
    System.out.flush();
    // The system frees the UiAutomation place of a process that is gone.
    System.exit(code);
  }

  /**
   * Hands `WindowManagerGlobal` the window manager before a framework class asks it for one, as a `KeyguardManager` does when
   * it is made. Left to look for itself, it reads the animator scale from `ApplicationSharedMemory` from Android 17 on, and
   * throws in a process that was not started as an app.
   */
  private static void holdWindowManager() throws ReflectiveOperationException {
    Field held;
    try {
      held = Class.forName("android.view.WindowManagerGlobal").getDeclaredField("sWindowManagerService");
    } catch (NoSuchFieldException elsewhere) {
      // An Android that keeps it under another name is left to its own look.
      return;
    }
    held.setAccessible(true);
    held.set(null, Screen.windowManager());
  }

  private static UiAutomation connect() throws Exception {
    HandlerThread thread = new HandlerThread("ui-automation");
    thread.start();
    Constructor<?> connection = Class.forName("android.app.UiAutomationConnection").getDeclaredConstructor();
    connection.setAccessible(true);
    Constructor<UiAutomation> constructor =
        UiAutomation.class.getDeclaredConstructor(Looper.class, Class.forName("android.app.IUiAutomationConnection"));
    constructor.setAccessible(true);
    UiAutomation ui = constructor.newInstance(thread.getLooper(), connection.newInstance());
    UiAutomation.class.getMethod("connect", int.class).invoke(ui, UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
    return ui;
  }

  private static final class ShellHost implements Host {
    private Context shell;

    @Override
    public Context context() throws Exception {
      if (shell == null) {
        Class<?> thread = Class.forName("android.app.ActivityThread");
        Object system = thread.getMethod("systemMain").invoke(null);
        shell = new ShellContext((Context) thread.getMethod("getSystemContext").invoke(system));
      }
      return shell;
    }

    @Override
    public String name() {
      return "app_process";
    }
  }

  /** The system context under the one package name the shell user may claim. */
  private static final class ShellContext extends ContextWrapper {
    ShellContext(Context base) {
      super(base);
    }

    @Override
    public String getPackageName() {
      return SHELL;
    }

    @Override
    public String getOpPackageName() {
      return SHELL;
    }

    @Override
    public AttributionSource getAttributionSource() {
      return new AttributionSource.Builder(Process.myUid()).setPackageName(SHELL).build();
    }

    @Override
    public Object getSystemService(String name) {
      if (!Context.CLIPBOARD_SERVICE.equals(name)) return super.getSystemService(name);
      try {
        // The base context's own manager would name the `android` package.
        Constructor<?> constructor = ClipboardManager.class.getDeclaredConstructor(Context.class, Handler.class);
        constructor.setAccessible(true);
        return constructor.newInstance(this, new Handler(Looper.getMainLooper()));
      } catch (ReflectiveOperationException failure) {
        throw new IllegalStateException(failure);
      }
    }
  }
}
