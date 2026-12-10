package dev.cpui;

import android.app.NativeActivity;
import android.graphics.Insets;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;

import java.util.List;

/**
 * A {@link NativeActivity} that lets input methods compose text, such as pinyin, into CPUI text
 * inputs.
 *
 * <p>Declare it in the manifest in place of {@code android.app.NativeActivity}.
 */
public class CpuiActivity extends NativeActivity {
    private CpuiInputView input;
    private volatile boolean nativeReady;

    /**
     * Delivers updated system bar, cutout and IME insets in physical pixels; registered by CPUI.
     */
    private static native void insetsChanged(int left, int top, int right, int bottom);

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        input = new CpuiInputView(this);
        addContentView(input, new ViewGroup.LayoutParams(1, 1));
        if (Build.VERSION.SDK_INT >= 30) {
            View decor = getWindow().getDecorView();
            decor.setOnApplyWindowInsetsListener((v, insets) -> {
                dispatchInsets(insets);
                return v.onApplyWindowInsets(insets);
            });
            decor.setWindowInsetsAnimationCallback(new InsetsAnimationCallback(this, decor));
        }
    }

    @Override
    protected void onDestroy() {
        nativeReady = false;
        super.onDestroy();
    }

    /** Starts text input and shows the keyboard, or stops it; called from native code. */
    public void setTextInput(boolean on) {
        runOnUiThread(() -> input.setActive(on));
    }

    /** Restarts text input when focus moves to another text input; called from native code. */
    public void restartTextInput() {
        runOnUiThread(() -> input.restart());
    }

    /** Enables insets callbacks after CPUI registers native methods and delivers initial insets. */
    public void enableInsetsCallback() {
        nativeReady = true;
        if (Build.VERSION.SDK_INT >= 30) {
            runOnUiThread(() -> dispatchInsets(getWindow().getDecorView().getRootWindowInsets()));
        }
    }

    private void dispatchInsets(WindowInsets insets) {
        if (Build.VERSION.SDK_INT < 30 || !nativeReady || insets == null) {
            return;
        }
        int types = WindowInsets.Type.systemBars()
                | WindowInsets.Type.displayCutout()
                | WindowInsets.Type.ime();
        Insets edges = insets.getInsets(types);
        insetsChanged(edges.left, edges.top, edges.right, edges.bottom);
    }

    private static final class InsetsAnimationCallback extends WindowInsetsAnimation.Callback {
        private final CpuiActivity activity;
        private final View decor;

        InsetsAnimationCallback(CpuiActivity activity, View decor) {
            super(DISPATCH_MODE_CONTINUE_ON_SUBTREE);
            this.activity = activity;
            this.decor = decor;
        }

        @Override
        public WindowInsets onProgress(
                WindowInsets insets, List<WindowInsetsAnimation> runningAnimations) {
            activity.dispatchInsets(insets);
            return insets;
        }

        @Override
        public void onEnd(WindowInsetsAnimation animation) {
            activity.dispatchInsets(decor.getRootWindowInsets());
        }
    }
}
