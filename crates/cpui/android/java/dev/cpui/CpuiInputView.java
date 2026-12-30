package dev.cpui;

import android.content.Context;
import android.text.InputType;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

/**
 * An invisible input view: it takes focus while a CPUI text input has it, and gives the input
 * method its connection.
 */
final class CpuiInputView extends View {
    final InputMethodManager imm;
    /** A CPUI text input has focus. */
    boolean active;
    private boolean password;
    private boolean multiline;
    private CpuiInputConnection connection;

    CpuiInputView(Context context) {
        super(context);
        imm = context.getSystemService(InputMethodManager.class);
        setFocusable(true);
        setFocusableInTouchMode(true);
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return active;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo info) {
        if (!active) {
            return null;
        }
        info.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        info.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
        if (password) {
            info.inputType |= InputType.TYPE_TEXT_VARIATION_PASSWORD;
        }
        if (multiline) {
            info.inputType |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
            info.imeOptions |= EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_ENTER_ACTION;
        } else {
            info.imeOptions |= EditorInfo.IME_ACTION_DONE;
        }
        info.initialSelStart = 0;
        info.initialSelEnd = 0;
        connection = new CpuiInputConnection(this);
        return connection;
    }

    void showKeyboard() {
        imm.showSoftInput(this, 0);
    }

    /** A new editor or a composition reset needs a fresh connection even if the view kept focus. */
    void setActive(boolean on, boolean password, boolean multiline) {
        boolean starting = on && !active;
        active = on;
        this.password = password;
        this.multiline = multiline;
        if (connection != null) {
            connection.reset();
            connection = null;
        }
        if (starting) {
            requestFocus();
        } else if (!on) {
            imm.hideSoftInputFromWindow(getWindowToken(), 0);
        }
        imm.restartInput(this);
        if (starting) {
            showKeyboard();
        }
    }
}
