package com.dmng.deskmelt.android

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import uniffi.dm_android.sixDigitCode

/** How many boxes the code has (`dm_client_core::main_view::SIX_DIGITS`). */
const val SIX_DIGITS = 6

/**
 * Six rounded boxes for the six digits "Pair with Code" shows on a server (G-94, `OneTimeCodeField` on the iPad), one
 * digit each, digits only. A text field under the boxes takes the typing, so pasting six digits and Backspace work as in
 * any field; the number keyboard comes up. What is kept of the typing is decided in Rust (`sixDigitCode`: six digits pasted
 * over six take every box). `focusesOnAppear`
 * puts the focus in the first box when the boxes appear (a host is already filled in, or the user switched to them).
 */
@Composable
fun OneTimeCodeField(
    digits: String,
    onChange: (String) -> Unit,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
    focusesOnAppear: Boolean = false,
) {
    var isFocused by remember { mutableStateOf(false) }
    val focusRequester = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (focusesOnAppear) focusRequester.requestFocus() }
    val description = stringResource(R.string.six_digit_code)
    BasicTextField(
        value = digits,
        onValueChange = { onChange(sixDigitCode(it, digits)) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword, autoCorrectEnabled = false, imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { onDone() }),
        modifier = modifier.focusRequester(focusRequester).onFocusChanged { isFocused = it.isFocused }.semantics { contentDescription = description },
        decorationBox = { innerTextField ->
            Box {
                // The field itself is there for the typing only; the boxes show what it holds.
                Box(Modifier.alpha(0f).size(1.dp)) { innerTextField() }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    val brand = MaterialTheme.brand
                    repeat(SIX_DIGITS) { index ->
                        val isCurrent = isFocused && index == minOf(digits.length, SIX_DIGITS - 1)
                        val shape = RoundedCornerShape(10.dp)
                        Box(
                            Modifier.size(width = 44.dp, height = 52.dp)
                                .background(MaterialTheme.colorScheme.surfaceVariant, shape)
                                .border(if (isCurrent) 2.dp else 1.dp, if (isCurrent) brand.brand else brand.cardBorder, shape),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(digits.getOrNull(index)?.toString() ?: "", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                        }
                    }
                }
            }
        },
    )
}
