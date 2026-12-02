using ClipStack.Core.Interop;

namespace ClipStack.Core.Clipboard;

internal static class ClipboardFormats
{
    /// <summary>
    /// Custom format we put on the clipboard right before writing our own content,
    /// so the monitor can ignore the resulting clipboard update (no feedback loop).
    /// </summary>
    public const string IgnoreMarkerName = "ClipStack.IgnoreNext";

    /// <summary>Set by password managers and Windows itself to keep content out of history.</summary>
    public const string ExcludeFromHistoryName = "ExcludeClipboardContentFromMonitorProcessing";

    /// <summary>DWORD; 0 asks Windows clipboard history not to store the content.</summary>
    public const string CanIncludeInClipboardHistoryName = "CanIncludeInClipboardHistory";

    /// <summary>DWORD; 0 asks Windows not to upload the content to cloud clipboard.</summary>
    public const string CanUploadToCloudClipboardName = "CanUploadToCloudClipboard";

    private static readonly Lazy<uint> IgnoreMarkerId = new(() => NativeMethods.RegisterClipboardFormatW(IgnoreMarkerName));
    private static readonly Lazy<uint> HtmlId = new(() => NativeMethods.RegisterClipboardFormatW("HTML Format"));
    private static readonly Lazy<uint> RtfId = new(() => NativeMethods.RegisterClipboardFormatW("Rich Text Format"));
    private static readonly Lazy<uint> PngId = new(() => NativeMethods.RegisterClipboardFormatW("PNG"));
    private static readonly Lazy<uint> ExcludeFromHistoryId = new(() => NativeMethods.RegisterClipboardFormatW(ExcludeFromHistoryName));
    private static readonly Lazy<uint> CanIncludeInHistoryId = new(() => NativeMethods.RegisterClipboardFormatW(CanIncludeInClipboardHistoryName));
    private static readonly Lazy<uint> CanUploadToCloudId = new(() => NativeMethods.RegisterClipboardFormatW(CanUploadToCloudClipboardName));

    public static uint IgnoreMarker => IgnoreMarkerId.Value;
    public static uint Html => HtmlId.Value;
    public static uint Rtf => RtfId.Value;
    public static uint Png => PngId.Value;
    public static uint ExcludeFromHistory => ExcludeFromHistoryId.Value;
    public static uint CanIncludeInClipboardHistory => CanIncludeInHistoryId.Value;
    public static uint CanUploadToCloudClipboard => CanUploadToCloudId.Value;
}
