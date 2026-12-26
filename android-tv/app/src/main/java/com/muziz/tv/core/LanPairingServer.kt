package com.muziz.tv.core

import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.Inet4Address
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.URLDecoder
import java.nio.charset.StandardCharsets
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

/**
 * Tiny LAN HTTP server so the user can sign in to Muziz TV from their phone or Mac
 * without typing a Google cookie on the TV remote.
 */
class LanPairingServer(
    private val port: Int = 18475,
    private val onCookieReceived: (String) -> Unit,
) {
    private val running = AtomicBoolean(false)
    private var socket: ServerSocket? = null

    fun start(): String {
        if (running.compareAndSet(false, true)) {
            thread(name = "MuzizLanPair", isDaemon = true) {
                runCatching {
                    val ss = ServerSocket(port)
                    socket = ss
                    while (running.get()) {
                        val client = ss.accept()
                        thread(isDaemon = true) { handleClient(client) }
                    }
                }
            }
        }
        val ip = detectLanIp() ?: "127.0.0.1"
        return "http://$ip:$port"
    }

    fun stop() {
        running.set(false)
        runCatching { socket?.close() }
        socket = null
    }

    private fun handleClient(client: java.net.Socket) {
        client.use { sock ->
            val reader = BufferedReader(InputStreamReader(sock.getInputStream(), StandardCharsets.UTF_8))
            val requestLine = reader.readLine() ?: return
            var contentLength = 0
            while (true) {
                val line = reader.readLine() ?: break
                if (line.isEmpty()) break
                if (line.lowercase().startsWith("content-length:")) {
                    contentLength = line.substringAfter(':').trim().toIntOrNull() ?: 0
                }
            }
            val bodyHtml = if (requestLine.startsWith("POST ")) {
                val chars = CharArray(contentLength.coerceAtMost(65536))
                var read = 0
                while (read < chars.size) {
                    val n = reader.read(chars, read, chars.size - read)
                    if (n <= 0) break
                    read += n
                }
                val rawBody = String(chars, 0, read)
                val cookie = rawBody
                    .split('&')
                    .firstOrNull { it.startsWith("cookie=") }
                    ?.substringAfter("cookie=")
                    ?.let { URLDecoder.decode(it, "UTF-8") }
                    ?.trim()
                    .orEmpty()
                if (cookie.isNotBlank()) {
                    onCookieReceived(cookie)
                    successHtml()
                } else {
                    formHtml("Cookie trống, vui lòng dán lại.")
                }
            } else {
                formHtml(null)
            }
            val bytes = bodyHtml.toByteArray(StandardCharsets.UTF_8)
            val out = sock.getOutputStream()
            val headers = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
            out.write(headers.toByteArray(StandardCharsets.UTF_8))
            out.write(bytes)
            out.flush()
        }
    }

    private fun formHtml(msg: String?) = """
        <!doctype html><html lang="vi"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
        <title>Đăng nhập Muziz TV</title>
        <style>body{background:#0b0b12;color:#f4f4f8;font-family:-apple-system,system-ui,sans-serif;padding:24px;max-width:560px;margin:auto}
        .card{background:rgba(255,255,255,.07);border:1px solid rgba(255,255,255,.14);border-radius:18px;padding:22px}
        textarea{width:100%;height:130px;background:#141422;color:#fff;border:1px solid rgba(255,255,255,.18);border-radius:12px;padding:12px;box-sizing:border-box}
        button{margin-top:14px;width:100%;padding:14px;border:0;border-radius:999px;background:#a855f7;color:#fff;font-weight:700;font-size:16px}
        .err{color:#f87171;margin-bottom:10px}</style></head><body><div class="card">
        <h2>Đăng nhập Muziz TV</h2>
        <p style="opacity:.75">Dán chuỗi Cookie từ <b>music.youtube.com</b> (có chứa <code>SAPISID</code> / <code>__Secure-3PAPISID</code>) để đồng bộ Bài hát đã thích & Playlist lên TV ngay lập tức.</p>
        ${if (msg != null) "<div class='err'>$msg</div>" else ""}
        <form method="POST"><textarea name="cookie" placeholder="Dán Cookie tài khoản Muziz vào đây..."></textarea>
        <button type="submit">Kết nối với Muziz TV</button></form></div></body></html>
    """.trimIndent()

    private fun successHtml() = """
        <!doctype html><html lang="vi"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
        <title>Thành công — Muziz TV</title>
        <style>body{background:#0b0b12;color:#f4f4f8;font-family:-apple-system,system-ui,sans-serif;padding:36px;text-align:center}</style>
        </head><body><h2 style="color:#34d399">Đã kết nối Muziz TV thành công!</h2>
        <p style="opacity:.75">Hãy quay lại màn hình TV — Bài hát đã thích & Thư viện của bạn đang tự động đồng bộ.</p></body></html>
    """.trimIndent()

    companion object {
        fun detectLanIp(): String? = runCatching {
            NetworkInterface.getNetworkInterfaces().toList()
                .filter { it.isUp && !it.isLoopback }
                .flatMap { it.inetAddresses.toList() }
                .filterIsInstance<Inet4Address>()
                .firstOrNull { !it.isLoopbackAddress && it.isSiteLocalAddress }
                ?.hostAddress
        }.getOrNull()
    }
}
