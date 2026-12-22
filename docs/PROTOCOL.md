# How PasteHop talks

The PC listens on TCP port 47821 (or any free port if that one is taken). The phone always does the dialling.

## Encryption

Connections use TLS 1.3, or TLS 1.2 on Android 8 and 9.

The PC makes its own certificate the first time it runs. The QR code contains the SHA-256 of that certificate, and the phone accepts that exact certificate and nothing else. A different PC on the same network cannot pose as yours.

## Pairing

The QR code holds:

```
pastehop://pair?v=1&h=<addresses>&p=<port>&f=<certificate SHA-256>&c=<one-time code>
```

The one-time code is 128 random bits. It works once, and only while the pairing screen is open, for at most five minutes. The phone trades it for its own 256 bit token. The PC stores only the SHA-256 of that token.

## Messages

Every message is a 4 byte big endian length followed by that many bytes of UTF-8 JSON.

| From | Message | Meaning |
|---|---|---|
| Phone | `{"t":"pair","code","name"}` | First contact, using the QR code |
| PC | `{"t":"paired","device","token","pc"}` | Accepted. Keep the token. |
| Phone | `{"t":"hello","device","token","name"}` | Every later connection |
| PC | `{"t":"welcome","pc"}` | Accepted |
| PC | `{"t":"denied"}` | Wrong code or token, or the phone was removed |
| PC | `{"t":"clip","id","text"}` | Put this on the clipboard |
| Phone | `{"t":"ack","id","ok"}` | Done, or failed |
| PC | `{"t":"ping"}` | Every 30 seconds |
| Phone | `{"t":"pong"}` | Still here |

Text is limited to 200 KB. Until a connection has proved who it is, it may send at most 4 KB, has 10 seconds, and shares 16 slots with every other unknown connection.

If no phone confirms a send within 4 seconds, the PC holds the text in memory for two minutes and delivers it when a phone comes back. Newer text replaces it. Clipboard text is never written to disk.

## Finding the PC again

When none of the known addresses answer, the phone broadcasts `{"find":"<first 16 characters of the certificate SHA-256>"}` on UDP port 47821. The PC replies `{"found":"<same>","port":<port>}`. The reply is only a hint. The certificate check still decides whether the phone connects.

## What this does not protect against

- Someone who can already read files in your user account on the PC can read the certificate's private key.
- Any app that can read the clipboard on either device can read text once it is there. That is true of all copy and paste.
- Someone who photographs the QR code while it is on screen, and is on the same network, can pair before you do. You would see their phone in the list and your own scan would fail.
