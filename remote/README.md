# Astrism Remote

The mobile companion connects directly to a running desktop, over a trusted LAN or Tailscale, or optionally over a [self-hosted encrypted Cloudflare relay](relay/README.md). The desktop owns projects, sessions, agent execution, approval callbacks and transcripts; the phone does not run a separate agent.

1. On desktop, open Settings → Core / Updates → Remote connection. Select your LAN or Tailscale IP address, enable the service, and copy the pairing link.
2. On Android, install the APK from the **Astrism Remote Android** Actions artifact and paste the link into the app. Alternatively, open the same link in a mobile browser. Tailscale peers must already be connected to the same tailnet.
3. Select a project and conversation. Read history, send or steer messages, stop a running turn, respond to existing approval/question cards, or open Diff. New conversations use the existing desktop Agent registry.

The desktop service is off at startup and binds only to the selected IP/port when enabled. Disabling it revokes its pairing token; already submitted Agent turns continue. Tailscale encrypts the network connection. Plain HTTP on a LAN is not encrypted; use it only on a trusted private network, or an explicitly configured HTTPS reverse proxy on the desktop. Direct mode needs no relay, external account, server-side secrets or remote shell API. A new enable generates a new pairing link.

The Android app is a thin WebView shell for the shared phone UI. Desktop builds embed the UI and serve it directly; the Android artifact does not include a second Agent implementation. Standard browser installation depends on the browser's secure-context rules.

Build Android with JDK 17, Android SDK 35, and Gradle 8.9:
```sh
gradle -p remote/android :app:assembleDebug
```
