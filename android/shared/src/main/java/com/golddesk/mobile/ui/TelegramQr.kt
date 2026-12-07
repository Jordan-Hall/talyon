package com.golddesk.mobile.ui

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.unit.dp
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter

/** [content] as a QR code, black on white whatever the theme, so any camera reads it. */
@Composable
internal fun QrImage(content: String, description: String) {
    val bitmap = remember(content) {
        val matrix = QRCodeWriter().encode(content, BarcodeFormat.QR_CODE, 512, 512)
        Bitmap.createBitmap(512, 512, Bitmap.Config.ARGB_8888).apply {
            val pixels = IntArray(512 * 512) { i -> if (matrix[i % 512, i / 512]) android.graphics.Color.BLACK else android.graphics.Color.WHITE }
            setPixels(pixels, 0, 512, 0, 0, 512, 512)
        }.asImageBitmap()
    }
    Image(bitmap, description, Modifier.size(256.dp))
}

@Composable
internal fun TelegramQr(link: String) {
    QrImage(link, "Telegram sign-in QR code")
    Hint("On another device: Telegram → Settings → Devices → Link Desktop Device. Scan this code and check the new session before confirming.")
}
