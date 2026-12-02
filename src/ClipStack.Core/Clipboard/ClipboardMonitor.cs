using System.Runtime.InteropServices;
using ClipStack.Core.Interop;
using ClipStack.Core.Logging;
using ClipStack.Core.Models;

namespace ClipStack.Core.Clipboard;

/// <summary>
/// Listens for clipboard updates on a dedicated STA thread. Reading the clipboard can block on
/// <c>OpenClipboard</c> retries, delayed rendering and DIB-to-PNG conversion, so keeping it off
/// the UI thread is what keeps the panel and the global hotkey responsive while a large
/// screenshot is being captured.
/// </summary>
public sealed class ClipboardMonitor : IDisposable
{
    private static readonly string OwnProcessName =
        Path.GetFileNameWithoutExtension(Environment.ProcessPath) ?? "ClipStack";

    private readonly ManualResetEventSlim _ready = new(false);
    private Thread? _thread;
    private uint _threadId;
    private Exception? _startError;
    private volatile bool _stop;
    private volatile bool _paused;
    private bool _disposed;

    /// <summary>Raised on the monitor's background thread.</summary>
    public event EventHandler<ClipPayload>? ClipboardChanged;

    public bool IsPaused
    {
        get => _paused;
        set => _paused = value;
    }

    public void Start()
    {
        if (_thread is not null || _disposed)
        {
            return;
        }

        _ready.Reset();
        _startError = null;
        _stop = false;

        var thread = new Thread(Run)
        {
            IsBackground = true,
            Name = "ClipStack.ClipboardMonitor",
        };
        thread.SetApartmentState(ApartmentState.STA);

        _thread = thread;
        thread.Start();

        if (!_ready.Wait(TimeSpan.FromSeconds(5)))
        {
            _thread = null;
            throw new TimeoutException("Clipboard monitor did not start within 5 seconds.");
        }

        if (_startError is { } error)
        {
            _thread = null;
            throw new InvalidOperationException("Clipboard monitor failed to start.", error);
        }
    }

    public void Stop()
    {
        var thread = _thread;
        if (thread is null)
        {
            return;
        }

        _stop = true;

        var threadId = _threadId;
        if (threadId != 0)
        {
            NativeMethods.PostThreadMessageW(threadId, NativeMethods.WM_QUIT, IntPtr.Zero, IntPtr.Zero);
        }

        if (!thread.Join(TimeSpan.FromSeconds(3)))
        {
            Log.Warn("Clipboard monitor thread did not stop in time");
        }

        _thread = null;
        _threadId = 0;
    }

    private void Run()
    {
        try
        {
            _threadId = NativeMethods.GetCurrentThreadId();

            // Create the thread's message queue before Start returns, so a Stop that arrives
            // before the loop's first GetMessage still finds a queue for WM_QUIT.
            NativeMethods.PeekMessageW(out _, IntPtr.Zero, 0, 0, 0);

            using var window = new NativeMessageWindow("ClipStack.ClipboardMonitor");
            window.MessageReceived += OnMessage;

            if (!NativeMethods.AddClipboardFormatListener(window.Handle))
            {
                throw new InvalidOperationException(
                    $"AddClipboardFormatListener failed: {Marshal.GetLastWin32Error()}");
            }

            _ready.Set();
            Log.Info("Clipboard monitor started");

            while (!_stop)
            {
                var result = NativeMethods.GetMessageW(out var message, IntPtr.Zero, 0, 0);
                if (result <= 0)
                {
                    break;
                }

                NativeMethods.TranslateMessage(ref message);
                NativeMethods.DispatchMessageW(ref message);
            }

            NativeMethods.RemoveClipboardFormatListener(window.Handle);
            Log.Info("Clipboard monitor stopped");
        }
        catch (Exception ex)
        {
            _startError = ex;
            _ready.Set();
            Log.Error("Clipboard monitor failed", ex);
        }
        finally
        {
            _threadId = 0;
        }
    }

    private void OnMessage(WindowMessage message)
    {
        if (message.Msg != NativeMethods.WM_CLIPBOARDUPDATE)
        {
            return;
        }

        message.Handled = true;

        if (IsPaused)
        {
            return;
        }

        try
        {
            var payload = ClipboardReader.Read(skipOwnWrites: true);
            if (payload is null)
            {
                return;
            }

            var foreground = NativeMethods.GetForegroundWindow();
            var (app, title) = WindowInfo.Describe(foreground);

            // When the panel itself owns the foreground window the real source is unknown;
            // recording "ClipStack" as the source would be misleading.
            if (string.Equals(app, OwnProcessName, StringComparison.OrdinalIgnoreCase))
            {
                app = null;
                title = null;
            }

            ClipboardChanged?.Invoke(this, payload.WithSource(app, title));
        }
        catch (Exception ex)
        {
            Log.Error("Clipboard read failed", ex);
        }
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        ClipboardChanged = null;
        Stop();
    }
}
