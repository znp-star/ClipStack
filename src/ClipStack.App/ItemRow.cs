using System.Globalization;
using System.IO;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using ClipStack.Core.Clipboard;
using ClipStack.Core.Logging;
using ClipStack.Core.Models;

namespace ClipStack.App;

/// <summary>
/// A list row: the stored item plus the one-line-per-item display data. Rows carry no
/// source, time, size or type label — the panel is a picker, not a log viewer.
/// </summary>
public sealed class ItemRow
{
    private static readonly Regex WhitespaceRun = new(@"\s{2,}", RegexOptions.Compiled);

    /// <summary>
    /// Long side of the hover preview. The tip is capped at 520x390 DIP, so 800 still looks sharp
    /// at 150% scale while keeping a 4K screenshot from decoding at native size.
    /// </summary>
    private const int PreviewLongSide = 800;

    /// <summary>
    /// How many hover previews stay decoded. One is enough for a single tip, a handful keeps a
    /// sweep up and down the list instant; the point is the ceiling, each entry is about 2MB.
    /// </summary>
    private const int PreviewCacheSize = 8;

    private static readonly PreviewCache Previews = new(PreviewCacheSize);

    // Captions are cheap strings, but decoding a 4K PNG header for every search keystroke is not.
    // The cache lives for one panel session, like the previews.
    private static readonly Dictionary<string, string> ImageCaptions = new(StringComparer.Ordinal);

    public ItemRow(ClipItem item)
    {
        Item = item;
        Thumbnail = ResolveThumbnail(item);

        if (item.Type == ClipType.Image)
        {
            Preview = ImageCaption(item);
            IsPreviewTrimmed = false;
        }
        else
        {
            (Preview, IsPreviewTrimmed) = BuildPreview(item);
        }
    }

    public ClipItem Item { get; }

    /// <summary>Row text, rendered as at most two wrapped lines.</summary>
    public string Preview { get; }

    /// <summary>
    /// True when <see cref="Preview"/> itself dropped content, so the row shows an ellipsis even if
    /// it happens to fit in two lines. The tip uses this to decide whether the full text is worth
    /// showing.
    /// </summary>
    public bool IsPreviewTrimmed { get; }

    public bool IsPinned => Item.Pinned;

    /// <summary>Image rows get a size caption, so the row is not just an unlabelled thumbnail.</summary>
    public bool IsImage => Item.Type == ClipType.Image;

    /// <summary>In-memory entry that never reached the database; the row wears a badge for it.</summary>
    public bool IsSensitive => Item.IsSensitive;

    public bool IsFile => Item.Type == ClipType.File;

    /// <summary>The small leading badge for rows without a thumbnail.</summary>
    public string TypeGlyph => Item.IsLink ? "↗" : IsFile ? "F" : Item.Type == ClipType.Image ? "I" : "T";

    public Visibility TypeBadgeVisibility => Thumbnail is null ? Visibility.Visible : Visibility.Collapsed;

    /// <summary>Compact trailing timestamp, e.g. "刚刚", "2 分钟", "昨天".</summary>
    public string RelativeTime => FormatRelativeTime(Item.LastUsedAtMs);

    /// <summary>First visible pinned row: draws the "置顶" section label.</summary>
    public bool ShowPinnedHeader { get; init; }

    /// <summary>Last visible pinned row with a flow below it: draws the one-pixel divider.</summary>
    public bool ShowPinnedDivider { get; init; }

    /// <summary>What a screen reader announces instead of the visual template.</summary>
    public string AccessibleName =>
        IsSensitive ? $"{Preview}，{RelativeTime}，未保存" : $"{Preview}，{RelativeTime}";

    /// <summary>All row kinds now carry a line of text; image rows show their size.</summary>
    public Visibility PreviewVisibility => Visibility.Visible;

    /// <summary>"未保存" chip: the row has no database record behind it, so say so.</summary>
    public Visibility SensitiveBadgeVisibility =>
        Item.IsSensitive ? Visibility.Visible : Visibility.Collapsed;

    /// <summary>
    /// Row thumbnail, either decoded from a stored PNG file or from the pixels a sensitive image
    /// keeps in memory. Bound directly by the row template.
    /// </summary>
    public ImageSource? Thumbnail { get; }

    /// <summary>
    /// Larger decode of the same pixels, used by the hover tip. Decoded on first hover and kept in
    /// a small LRU rather than on the row: rows are rebuilt on every open, and keeping one per row
    /// would hold every preview the pointer ever crossed.
    /// </summary>
    public ImageSource? PreviewImage => Previews.Get(CacheKey, DecodePreview);

    /// <summary>Drops every decoded preview and image caption; the panel calls this when it hides.</summary>
    public static void ClearPreviewCache()
    {
        Previews.Clear();
        ImageCaptions.Clear();
    }

    private string CacheKey =>
        string.IsNullOrEmpty(Item.ContentHash) ? $"#{Item.Id}" : Item.ContentHash;

    private ImageSource? DecodePreview()
    {
        try
        {
            if (Item.ImageBytes is { Length: > 0 } bytes)
            {
                return PreviewFromBytes(bytes);
            }

            var path = ResolveThumbnailPath(Item);
            return path is null ? null : PreviewFromFile(path);
        }
        catch (Exception ex)
        {
            // A broken or locked file must not take the panel down; the tip simply never opens.
            Log.Warn($"Preview could not be decoded: {ex.Message}");
            return null;
        }
    }

    /// <summary>
    /// Image items point at their stored PNG. File items can show a thumbnail too when they hold
    /// a single image file, so copying a screenshot file does not look like an opaque path.
    /// </summary>
    private static ImageSource? ResolveThumbnail(ClipItem item)
    {
        if (item.ImageBytes is { Length: > 0 } bytes)
        {
            return FromBytes(bytes);
        }

        var path = ResolveThumbnailPath(item);
        return path is null ? null : FromFile(path);
    }

    private static string? ResolveThumbnailPath(ClipItem item)
    {
        if (item.Type == ClipType.Image)
        {
            return string.IsNullOrEmpty(item.ImagePath) || !File.Exists(item.ImagePath) ? null : item.ImagePath;
        }

        if (item.Type != ClipType.File)
        {
            return null;
        }

        var paths = (item.Text ?? string.Empty).Split("\r\n", StringSplitOptions.RemoveEmptyEntries);
        return paths.Length == 1 && ClipFileTypes.IsImageFile(paths[0]) && File.Exists(paths[0])
            ? paths[0]
            : null;
    }

    /// <summary>Decoding at roughly twice the display size keeps big screenshots cheap.</summary>
    private static ImageSource FromFile(string path)
    {
        var bitmap = new BitmapImage();
        bitmap.BeginInit();
        bitmap.CacheOption = BitmapCacheOption.OnDemand;
        // WPF keeps its own cache keyed by URI; without this a dropped row would leave its pixels
        // behind and clearing the list would not actually free anything.
        bitmap.CreateOptions = BitmapCreateOptions.IgnoreImageCache;
        bitmap.DecodePixelWidth = 112;
        bitmap.UriSource = new Uri(path);
        bitmap.EndInit();
        return bitmap;
    }

    private static ImageSource FromBytes(byte[] png)
    {
        using var stream = new MemoryStream(png, writable: false);
        var bitmap = new BitmapImage();
        bitmap.BeginInit();
        bitmap.CacheOption = BitmapCacheOption.OnLoad;
        bitmap.DecodePixelWidth = 112;
        bitmap.StreamSource = stream;
        bitmap.EndInit();
        bitmap.Freeze();
        return bitmap;
    }

    private static ImageSource PreviewFromFile(string path)
    {
        int width;
        int height;

        using (var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
        {
            (width, height) = ReadPixelSize(stream);
        }

        var bitmap = new BitmapImage();
        bitmap.BeginInit();
        bitmap.CacheOption = BitmapCacheOption.OnLoad;
        ApplyLongSide(bitmap, width, height);
        bitmap.CreateOptions = BitmapCreateOptions.IgnoreImageCache;
        bitmap.UriSource = new Uri(path);
        bitmap.EndInit();
        bitmap.Freeze();
        return bitmap;
    }

    private static ImageSource PreviewFromBytes(byte[] png)
    {
        using var stream = new MemoryStream(png, writable: false);
        var (width, height) = ReadPixelSize(stream);
        stream.Position = 0;

        var bitmap = new BitmapImage();
        bitmap.BeginInit();
        bitmap.CacheOption = BitmapCacheOption.OnLoad;
        ApplyLongSide(bitmap, width, height);
        bitmap.StreamSource = stream;
        bitmap.EndInit();
        bitmap.Freeze();
        return bitmap;
    }

    /// <summary>
    /// Reads just the header: setting both DecodePixelWidth and DecodePixelHeight would stretch the
    /// image, so the long side is capped and the other axis follows the aspect ratio.
    /// </summary>
    private static (int Width, int Height) ReadPixelSize(Stream stream)
    {
        var decoder = BitmapDecoder.Create(stream, BitmapCreateOptions.DelayCreation, BitmapCacheOption.None);
        var frame = decoder.Frames[0];
        return (frame.PixelWidth, frame.PixelHeight);
    }

    private static void ApplyLongSide(BitmapImage bitmap, int width, int height)
    {
        if (width <= 0 || height <= 0)
        {
            return;
        }

        if (width >= height)
        {
            if (width > PreviewLongSide)
            {
                bitmap.DecodePixelWidth = PreviewLongSide;
            }
        }
        else if (height > PreviewLongSide)
        {
            bitmap.DecodePixelHeight = PreviewLongSide;
        }
    }

    /// <summary>
    /// A screenshot row is a thumbnail plus a size caption; the size is what tells two white
    /// screenshots apart without hovering for the large preview.
    /// </summary>
    private static string ImageCaption(ClipItem item)
    {
        var key = string.IsNullOrEmpty(item.ContentHash) ? $"#{item.Id}" : item.ContentHash;
        if (ImageCaptions.TryGetValue(key, out var cached))
        {
            return cached;
        }

        var caption = "图片";
        try
        {
            var (width, height) = ReadStoredImageSize(item);
            if (width > 0 && height > 0)
            {
                caption = $"图片 · {width}×{height}";
            }
        }
        catch (Exception ex)
        {
            // A broken or locked image still gets a usable row; only the size is missing.
            Log.Warn($"Image size could not be read: {ex.Message}");
        }

        ImageCaptions[key] = caption;
        return caption;
    }

    private static (int Width, int Height) ReadStoredImageSize(ClipItem item)
    {
        if (item.ImageBytes is { Length: > 0 } bytes)
        {
            using var stream = new MemoryStream(bytes, writable: false);
            return ReadPixelSize(stream);
        }

        var path = ResolveThumbnailPath(item);
        if (path is null)
        {
            return (0, 0);
        }

        using var file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
        return ReadPixelSize(file);
    }

    private static string FormatRelativeTime(long timestampMs)
    {
        var then = DateTimeOffset.FromUnixTimeMilliseconds(timestampMs);
        var delta = DateTimeOffset.UtcNow - then;

        if (delta < TimeSpan.FromMinutes(1))
        {
            return "刚刚";
        }

        if (delta < TimeSpan.FromHours(1))
        {
            return $"{Math.Max(1, (int)delta.TotalMinutes)} 分钟";
        }

        if (delta < TimeSpan.FromHours(24))
        {
            return $"{Math.Max(1, (int)delta.TotalHours)} 小时";
        }

        var local = then.ToLocalTime();
        if (local.Date == DateTime.Today.AddDays(-1))
        {
            return "昨天";
        }

        if (delta < TimeSpan.FromDays(7))
        {
            return $"{Math.Max(1, (int)delta.TotalDays)} 天";
        }

        return local.ToString("MM-dd", CultureInfo.InvariantCulture);
    }

    private static (string Text, bool Trimmed) BuildPreview(ClipItem item)
    {
        if (item.Type == ClipType.File)
        {
            var paths = (item.Text ?? string.Empty).Split("\r\n", StringSplitOptions.RemoveEmptyEntries);
            if (paths.Length == 0)
            {
                return ("（空文件列表）", false);
            }

            var names = paths.Take(2).Select(p => Path.GetFileName(p.TrimEnd('\\', '/')));
            var preview = string.Join("，", names);
            return paths.Length > 2
                ? ($"{preview} 等 {paths.Length} 个文件", true)
                : (preview, false);
        }

        if (item.Type == ClipType.Image)
        {
            return (string.Empty, false);
        }

        var text = (item.Text ?? string.Empty)
            .Replace("\r\n", " ")
            .Replace('\n', ' ')
            .Replace('\r', ' ')
            .Replace('\t', ' ');
        text = WhitespaceRun.Replace(text, " ").Trim();

        if (text.Length == 0)
        {
            return ("（空白内容）", false);
        }

        return text.Length > 240 ? (text[..240] + "…", true) : (text, false);
    }
}
