package com.dmng.deskmelt.android

import android.content.Context
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager

/**
 * S-A5 (docs/plan/android-client-plan.md): the view that receives what the soft keyboard types, to find out how Gboard's
 * Japanese input arrives through [InputConnection] before the stage forwards it. Nothing is sent to a server: every call
 * is reported to [onEvent] (and logcat, tag `DeskMeltIme`). The reports contain what was typed: only the test box uses them;
 * the stage passes a callback that does nothing.
 *
 * The mapping the stage will use is iOS's (`TextInputBar`): text the keyboard has *committed* becomes `InputEvent.text`,
 * text still being composed stays with the keyboard, and an edit with nothing left to edit (backspace on the empty field,
 * Return) becomes a key event for the remote window. The field is kept empty after a commit, as iOS's is, so that a
 * backspace on it means "delete in the remote window".
 */
class RemoteTextInputView(
    context: Context,
    private val onEvent: (String) -> Unit,
    private val sink: Sink? = null,
) : View(context) {
    /** Where the stage takes what the keyboard produced (null in the S-A5 test, which only reports). */
    interface Sink {
        /** Text the keyboard committed. */
        fun text(text: String)

        /** A key the keyboard sent as an event (`KeyEvent.KEYCODE_*`), down or up. */
        fun key(androidKeyCode: Int, isDown: Boolean, isRepeat: Boolean)

        /** A key of a hardware keyboard, before the input method sees it: true when it was sent (and is not the IME's). */
        fun hardwareKey(event: KeyEvent): Boolean = false

        /**
         * A character key the input method handed back as a key event (Gboard in its direct English mode gives the letters of a
         * hardware keyboard back this way instead of committing them), while the window types with the device's own input
         * method: true when it was typed as text, so that it is not passed on to the activity as a key.
         */
        fun typedKey(event: KeyEvent): Boolean = false

        /** What the keyboard is composing now (empty when it is not): the stage shows it, as the view itself has no picture. */
        fun composing(text: String) {}
    }

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        setOnClickListener { showKeyboard() }
    }

    // The hardware keys reach the input method before the activity, and `dispatchKeyEventPreIme` is only asked of the view that
    // has the focus: without it Gboard takes the letters (they show up as composing text and never reach the remote window).
    // `requestFocus()` in the stage's factory runs before the view is attached and does nothing, so the stage's view takes the
    // focus when it is attached, when the window gets the focus, and back when something else (a tap on Compose) took it.
    // The S-A5 test box (no sink) keeps the old behaviour.
    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        if (sink != null) requestFocus()
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (sink != null && hasWindowFocus) requestFocus()
    }

    override fun onFocusChanged(gainFocus: Boolean, direction: Int, previouslyFocusedRect: android.graphics.Rect?) {
        super.onFocusChanged(gainFocus, direction, previouslyFocusedRect)
        if (sink != null && !gainFocus) post { regainFocus() }
    }

    private fun regainFocus() {
        if (!isAttachedToWindow || !hasWindowFocus() || isFocused) return
        // An editable field of another view keeps the focus it took (the stage has none today).
        if (rootView.findFocus() is android.widget.EditText) return
        requestFocus()
    }

    fun showKeyboard() {
        requestFocus()
        context.getSystemService(InputMethodManager::class.java)?.showSoftInput(this, 0)
    }

    override fun onCheckIsTextEditor(): Boolean = true

    /**
     * The keys of a hardware keyboard go to the remote window as keys, before the input method turns them into text: the
     * remote machine's input method does the typing, as for the Mac client. What the soft keyboard sends arrives through the
     * [InputConnection] instead.
     */
    override fun dispatchKeyEventPreIme(event: KeyEvent): Boolean {
        if (isFromHardwareKeyboard(event) && sink?.hardwareKey(event) == true) return true
        return super.dispatchKeyEventPreIme(event)
    }

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        // Plain text without suggestions or auto-correction (the remote app does its own), a Return that is a key and not
        // an action, and no full-screen extract UI over the stage in landscape.
        outAttrs.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        outAttrs.imeOptions = EditorInfo.IME_ACTION_NONE or EditorInfo.IME_FLAG_NO_ENTER_ACTION or
            EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        onEvent("onCreateInputConnection inputType=0x${outAttrs.inputType.toString(16)} imeOptions=0x${outAttrs.imeOptions.toString(16)}")
        return Connection(this, onEvent, sink)
    }

    private class Connection(view: View, private val onEvent: (String) -> Unit, private val sink: Sink?) : BaseInputConnection(view, true) {
        /** What is composing now (Gboard keeps the picture of it; the remote window has not seen it). */
        private fun composing(): String {
            val editable = editable ?: return ""
            val start = getComposingSpanStart(editable)
            val end = getComposingSpanEnd(editable)
            return if (start in 0..end) editable.substring(start, end) else ""
        }

        override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
            val result = super.setComposingText(text, newCursorPosition)
            onEvent("setComposingText '$text' -> composing='${composing()}' (stays local)")
            sink?.composing(composing())
            return result
        }

        override fun finishComposingText(): Boolean {
            val before = composing()
            val result = super.finishComposingText()
            onEvent("finishComposingText composing was '$before'")
            // What was composing is final now: it is typed as it is. Left in the field, which nobody sees, it would also
            // make the next Backspace edit the field instead of deleting in the remote window.
            val remaining = editable?.toString().orEmpty()
            if (remaining.isNotEmpty()) {
                sink?.text(remaining)
                editable?.clear()
            }
            sink?.composing("")
            return result
        }

        override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
            val result = super.commitText(text, newCursorPosition)
            onEvent("commitText '$text' -> InputEvent.text('$text')")
            sink?.text(text.toString())
            // The remote window holds the text now: leave the field empty.
            editable?.clear()
            sink?.composing("")
            return result
        }

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            val editable = editable
            val isEmpty = editable == null || editable.isEmpty()
            val result = super.deleteSurroundingText(beforeLength, afterLength)
            onEvent(
                "deleteSurroundingText before=$beforeLength after=$afterLength field=" +
                    if (isEmpty) "empty -> key Backspace(0x33) x$beforeLength" else "'${editable}' -> edits the field",
            )
            if (isEmpty && beforeLength > 0) {
                repeat(beforeLength) {
                    sink?.key(KeyEvent.KEYCODE_DEL, true, false)
                    sink?.key(KeyEvent.KEYCODE_DEL, false, false)
                }
            } else {
                // The field was edited: what is still composing in it may have changed.
                sink?.composing(composing())
            }
            return result
        }

        override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean {
            val editable = editable
            val isEmpty = editable == null || editable.isEmpty()
            onEvent("deleteSurroundingTextInCodePoints before=$beforeLength after=$afterLength")
            val result = super.deleteSurroundingTextInCodePoints(beforeLength, afterLength)
            if (isEmpty && beforeLength > 0) {
                repeat(beforeLength) {
                    sink?.key(KeyEvent.KEYCODE_DEL, true, false)
                    sink?.key(KeyEvent.KEYCODE_DEL, false, false)
                }
            }
            return result
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            val action = if (event.action == KeyEvent.ACTION_DOWN) "down" else "up"
            val mapped = when (event.keyCode) {
                KeyEvent.KEYCODE_DEL -> "Backspace(0x33)"
                KeyEvent.KEYCODE_ENTER -> "Return(0x24)"
                KeyEvent.KEYCODE_TAB -> "Tab(0x30)"
                KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN -> "arrow"
                else -> "?"
            }
            onEvent("sendKeyEvent ${KeyEvent.keyCodeToString(event.keyCode)} $action meta=${event.metaState} -> key $mapped")
            if (sink?.typedKey(event) == true) return true
            sink?.key(event.keyCode, event.action == KeyEvent.ACTION_DOWN, event.repeatCount > 0)
            return super.sendKeyEvent(event)
        }

        override fun performEditorAction(actionCode: Int): Boolean {
            onEvent("performEditorAction $actionCode")
            return super.performEditorAction(actionCode)
        }
    }
}

/** Whether the key comes from a keyboard attached to the device (not the soft keyboard, not a game controller). */
fun isFromHardwareKeyboard(event: KeyEvent): Boolean =
    event.flags and KeyEvent.FLAG_SOFT_KEYBOARD == 0 &&
        event.source and android.view.InputDevice.SOURCE_KEYBOARD == android.view.InputDevice.SOURCE_KEYBOARD &&
        event.source and android.view.InputDevice.SOURCE_GAMEPAD != android.view.InputDevice.SOURCE_GAMEPAD &&
        event.device?.isVirtual != true
