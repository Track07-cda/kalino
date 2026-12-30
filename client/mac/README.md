# kalino-agent for macOS

The part of Kalino that sees a Mac's screen and works its mouse and keys, inside Kalino.app with Kalino's window. The
installer and `uv tool install kalino` bring it already built, and `kalino` starts it.

To work on it:

```bash
cd client/mac
swift build -c release      # .build/release/kalino-agent
swift build -c release --arch x86_64    # an Intel Mac's, on either Mac: .build/x86_64-apple-macosx/release
```

The first `kalino` asks for Screen Recording, Accessibility, Input Monitoring and Microphone.
