package dev.e2e.android;

import android.app.Instrumentation;
import android.app.UiAutomation;
import android.content.Context;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import java.io.IOException;

/** Runs the same server under `am instrument`, for a device that refuses it under `app_process`. */
public final class EngineInstrumentation extends Instrumentation {
  private String socket;
  /** The socket of a file, which closes when nothing holds it. */
  private LocalSocket bound;

  @Override
  public void onCreate(Bundle arguments) {
    super.onCreate(arguments);
    socket = arguments.getString("socket");
    start();
  }

  @Override
  public void onStart() {
    Bundle result = new Bundle();
    int code = 0;
    try {
      LocalServerSocket server = listen();
      // The driver asks for the app's first screen once this server answers. An app that is still starting then never
      // shows it on apksim, where this server runs inside the app it drives.
      runOnMainSync(() -> {});
      UiAutomation ui = getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
      if (Build.VERSION.SDK_INT >= 29) ui.adoptShellPermissionIdentity();
      Core core = new Core(ui, new Host() {
        @Override
        public Context context() {
          return getContext();
        }

        @Override
        public String name() {
          return "instrumentation";
        }
      });
      Bundle ready = new Bundle();
      ready.putString("e2e-ready", "true");
      sendStatus(1, ready);
      core.serve(server, () -> finish(1, new Bundle()));
    } catch (Throwable failure) {
      result.putString("error", Log.getStackTraceString(failure));
      code = 1;
    }
    finish(code, result);
  }

  /**
   * A name that is a path names a socket file. apksim has no adb to reach an abstract name through, and the driver there is
   * a process of the same machine.
   */
  private LocalServerSocket listen() throws IOException {
    if (!socket.startsWith("/")) return new LocalServerSocket(socket);
    bound = new LocalSocket();
    bound.bind(new LocalSocketAddress(socket, LocalSocketAddress.Namespace.FILESYSTEM));
    return new LocalServerSocket(bound.getFileDescriptor());
  }
}
