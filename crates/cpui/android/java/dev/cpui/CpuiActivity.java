package dev.cpui;

import android.app.NativeActivity;
import android.os.Build;
import android.os.Bundle;
import android.view.ViewGroup;
import android.view.WindowInsetsController;

/**
 * A {@link NativeActivity} that lets input methods compose text, such as pinyin, into CPUI text
 * inputs.
 *
 * <p>Declare it in the manifest in place of {@code android.app.NativeActivity}.
 */
public class CpuiActivity extends NativeActivity {
    private static final int LIGHT_BARS = 0x8 | 0x10;

    private CpuiInputView input;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        input = new CpuiInputView(this);
        addContentView(input, new ViewGroup.LayoutParams(1, 1));
    }

    /** Starts text input and shows the keyboard, or stops it; called from native code. */
    public void setTextInput(boolean on) {
        runOnUiThread(() -> input.setActive(on));
    }

    /** Restarts text input when focus moves to another text input; called from native code. */
    public void restartTextInput() {
        runOnUiThread(() -> input.restart());
    }

    /** Light themes get dark system bar icons. Requires Android 11 (API 30). */
    public void setBarAppearance(boolean dark) {
        if (Build.VERSION.SDK_INT < 30) {
            return;
        }
        runOnUiThread(() -> {
            WindowInsetsController controller = getWindow().getInsetsController();
            if (controller == null) {
                return;
            }
            controller.setSystemBarsAppearance(dark ? 0 : LIGHT_BARS, LIGHT_BARS);
        });
    }
}
