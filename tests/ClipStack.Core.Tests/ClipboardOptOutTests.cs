using System.Runtime.InteropServices;
using ClipStack.Core.Clipboard;
using ClipStack.Core.Models;

namespace ClipStack.Core.Tests;

/// <summary>
/// Exercises the Windows opt-out formats through the real clipboard, like the round-trip tests.
/// The clipboard is shared machine state, so a failed write simply skips the assertion.
/// </summary>
[Collection("clipboard")]
public sealed class ClipboardOptOutTests
{
    [Theory]
    [InlineData("CanIncludeInClipboardHistory")]
    [InlineData("CanUploadToCloudClipboard")]
    public void ZeroValueMarksPayloadExcluded(string formatName)
    {
        RunOnSta(() =>
        {
            if (!ClipboardWriter.TryWrite(ClipPayload.ForText("opt-out probe")))
            {
                return;
            }

            if (!TrySetDwordFormat(formatName, 0))
            {
                return;
            }

            var read = ReadWithRetry();
            Assert.NotNull(read);
            Assert.True(read!.Excluded);
        });
    }

    [Fact]
    public void NonZeroValueDoesNotMarkPayloadExcluded()
    {
        RunOnSta(() =>
        {
            if (!ClipboardWriter.TryWrite(ClipPayload.ForText("allowed probe")))
            {
                return;
            }

            if (!TrySetDwordFormat("CanIncludeInClipboardHistory", 1))
            {
                return;
            }

            var read = ReadWithRetry();
            Assert.NotNull(read);
            Assert.False(read!.Excluded);
        });
    }

    private const uint GmemMoveable = 0x0002;

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool OpenClipboard(IntPtr hWndNewOwner);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool CloseClipboard();

    [DllImport("user32.dll", SetLastError = true)]
    private static extern IntPtr SetClipboardData(uint uFormat, IntPtr hMem);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern uint RegisterClipboardFormat(string lpszFormat);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr GlobalAlloc(uint uFlags, UIntPtr dwBytes);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr GlobalFree(IntPtr hMem);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr GlobalLock(IntPtr hMem);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GlobalUnlock(IntPtr hMem);

    /// <summary>The history service can grab the clipboard for a moment after the update.</summary>
    private static ClipPayload? ReadWithRetry()
    {
        for (var attempt = 0; attempt < 10; attempt++)
        {
            if (attempt > 0)
            {
                Thread.Sleep(50);
            }

            var payload = ClipboardReader.Read(skipOwnWrites: false);
            if (payload is not null)
            {
                return payload;
            }
        }

        return null;
    }

    private static bool TrySetDwordFormat(string name, uint value)
    {
        var format = RegisterClipboardFormat(name);
        if (format == 0 || !OpenClipboard(IntPtr.Zero))
        {
            return false;
        }

        try
        {
            var handle = GlobalAlloc(GmemMoveable, (UIntPtr)sizeof(uint));
            if (handle == IntPtr.Zero)
            {
                return false;
            }

            var pointer = GlobalLock(handle);
            if (pointer == IntPtr.Zero)
            {
                GlobalFree(handle);
                return false;
            }

            try
            {
                Marshal.WriteInt32(pointer, unchecked((int)value));
            }
            finally
            {
                GlobalUnlock(handle);
            }

            if (SetClipboardData(format, handle) == IntPtr.Zero)
            {
                GlobalFree(handle);
                return false;
            }

            return true;
        }
        finally
        {
            CloseClipboard();
        }
    }

    private static void RunOnSta(Action action)
    {
        Exception? failure = null;
        var thread = new Thread(() =>
        {
            try
            {
                action();
            }
            catch (Exception ex)
            {
                failure = ex;
            }
        });

        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        thread.Join();

        if (failure is not null)
        {
            throw failure;
        }
    }
}
