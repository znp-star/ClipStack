using System.Collections.ObjectModel;
using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;
using ClipStack.App.Interop;
using ClipStack.Core.Interop;
using ClipStack.Core.Logging;
using ClipStack.Core.Models;
using ClipStack.Core.Settings;
using ClipStack.Core.Storage;

namespace ClipStack.App;

public partial class MainWindow : Window
{
    private const int MaxRows = 200;
    private const double MinPanelWidth = 320;
    private const double MinPanelHeight = 320;

    /// <summary>Approximate row height for PageUp/PageDown: 44px card plus its 5px gap.</summary>
    private const double RowHeight = 50;

    /// <summary>Characters the text tip shows before it stops. Pasted logs can be megabytes.</summary>
    private const int TipTextLimit = 4000;

    private static readonly TimeSpan PanelAnimation = TimeSpan.FromMilliseconds(120);

    private readonly ItemStore _store;
    private readonly SettingsStore _settings;
    private readonly SensitiveQueue _queue;
    private readonly ObservableCollection<ItemRow> _rows = [];
    private readonly DispatcherTimer _tipDelay = new() { Interval = TimeSpan.FromMilliseconds(280) };

    /// <summary>Typing should not run a database query per keystroke.</summary>
    private readonly DispatcherTimer _searchDelay = new() { Interval = TimeSpan.FromMilliseconds(140) };
    private Dictionary<HotkeyAction, HotkeyGesture> _hotkeys = Hotkeys.Resolve(null);
    private IntPtr _target;

    // Which control inside the target had the caret when the panel opened; null when the app does
    // not expose UI Automation and the callers fall back to plain window activation.
    private FocusRestore? _targetFocus;
    private Monitors.MonitorInfo _monitor;
    private ClipType? _filter;
    private bool _linksOnly;
    private bool _sensitiveOnly;
    private bool _suppressDeactivate;

    // Set while ShowPanel resets the search box and filter bar: each reset normally raises its
    // change event, and letting those refresh would rebuild the list two or three times before
    // the panel is even on screen.
    private bool _suppressRefresh;
    private bool _ready;
    private bool _previewTip = true;

    // Whether the pinned block is open. Mirrors AppSettings.PinnedExpanded, which is written on
    // every toggle: the panel is meant to come back the way it was left, even after a reboot.
    private bool _pinnedExpanded = true;

    // Pinned rows the current filter and search would show, so a folded block can say how much it
    // is holding back.
    private int _pinnedCount;

    // The row the tip is anchored to, and the one it is about to be. Keeping both lets a pointer
    // move cancel a pending tip and close a visible one on the row it was opened for.
    private FrameworkElement? _tipAnchor;
    private ItemRow? _pendingRow;
    private FrameworkElement? _pendingAnchor;

    // Where the pointer sat when the panel appeared, and whether it has moved since. The panel
    // opens under the cursor, so the row that happens to be there must not steal the remembered
    // landing row until the hand actually moves.
    private Point _showPointer;
    private bool _pointerArmed;

    /// <summary>How far the pointer has to travel before it may take the selection over, in DIP.</summary>
    private const double PointerArmDistance = 4;

    /// <summary>How long a wheel gesture keeps the pointer from stealing the selection, in ms.</summary>
    private const long ScrollSettleMs = 150;

    /// <summary>Timestamp of the last scroll tick, so a wheel gesture is not read as a pointer move.</summary>
    private long _lastScrollTicks;

    public MainWindow(ItemStore store, SettingsStore settings, SensitiveQueue queue)
    {
        _store = store;
        _settings = settings;
        _queue = queue;
        InitializeComponent();

        // The panel's first paint has to match the remembered shape, before any rows exist.
        _pinnedExpanded = _settings.Current.PinnedExpanded;
        UpdatePinnedToggle();

        ItemList.ItemsSource = _rows;
        PreviewKeyDown += OnPreviewKeyDown;
        Deactivated += OnDeactivated;
        SourceInitialized += OnSourceInitialized;
        IsVisibleChanged += OnIsVisibleChanged;
        _tipDelay.Tick += OnTipDelayElapsed;
        _searchDelay.Tick += OnSearchDelayElapsed;

        _ready = true;
        UpdateHints();
    }

    /// <summary>Raised when the panel asks for the history to be cleared (a configurable hotkey).</summary>
    public event Action? ClearHistoryRequested;

    /// <summary>Rebinds the panel hotkeys and refreshes the footer hint line.</summary>
    public void ApplyHotkeys(IReadOnlyDictionary<HotkeyAction, HotkeyGesture> table)
    {
        _hotkeys = new Dictionary<HotkeyAction, HotkeyGesture>(table);
        UpdateHints();
    }

    /// <summary>Retunes the sensitive queue without a restart.</summary>
    public void ApplySensitiveTtl(int minutes) =>
        _queue.Ttl = TimeSpan.FromMinutes(Math.Clamp(minutes, 1, 60));

    /// <summary>Turns the row preview tip on or off, closing one that is already up.</summary>
    public void ApplyPreviewTip(bool enabled)
    {
        _previewTip = enabled;

        if (!enabled)
        {
            HideRowTip();
        }
    }

    /// <summary>
    /// Shows a dialog owned by the panel without the panel hiding itself behind it — losing
    /// activation to our own child window is not a reason to disappear. Focus returns to the
    /// search box when the dialog closes.
    /// </summary>
    public bool? ShowDialogSuppressed(Window dialog)
    {
        dialog.Owner = this;
        _suppressDeactivate = true;

        try
        {
            return dialog.ShowDialog();
        }
        finally
        {
            _suppressDeactivate = false;

            // Only reclaim focus if the panel is still on screen. The settings dialog can be
            // opened from the tray, where the panel is hidden — ForceForeground calls
            // ShowWindow(SW_RESTORE), which would un-hide the native window behind WPF's back and
            // leave an unpainted rectangle on the desktop (WPF still thinks it is hidden, so it
            // never lays the content out).
            if (IsVisible)
            {
                var hwnd = new WindowInteropHelper(this).Handle;
                WindowActivation.ForceForeground(hwnd);
                Activate();
                SearchBox.Focus();
            }
        }
    }

    private void UpdateHints()
    {
        string Key(HotkeyAction action) => HotkeyGesture.Format(_hotkeys[action]);

        var select = new HotkeyHint("↑↓", "选择");
        var paste = new HotkeyHint(Key(HotkeyAction.Paste), "粘贴");
        var pastePlain = new HotkeyHint(Key(HotkeyAction.PastePlain), "纯文本");
        var pin = new HotkeyHint(Key(HotkeyAction.Pin), "置顶");
        var edit = new HotkeyHint(Key(HotkeyAction.Edit), "编辑");
        var delete = new HotkeyHint(Key(HotkeyAction.Delete), "删除");
        var filter = new HotkeyHint(Key(HotkeyAction.CycleFilter), "换过滤");
        var close = new HotkeyHint("Esc", "清空/关闭");

        // Keep the four actions a picker needs in sight; the rest live behind the "?".
        HintsList.ItemsSource = new[] { select, paste, pin, close };
        UpdateMoreHints(new[] { pastePlain, edit, delete, filter });
    }

    /// <summary>Builds the hover tooltip for the shortcuts that did not fit in the footer.</summary>
    private void UpdateMoreHints(IReadOnlyList<HotkeyHint> hints)
    {
        if (hints.Count == 0)
        {
            MoreHintsButton.Visibility = Visibility.Collapsed;
            MoreHintsButton.ToolTip = null;
            return;
        }

        var list = new ItemsControl
        {
            ItemsSource = hints,
            ItemTemplate = (DataTemplate)FindResource("HotkeyHintTemplate"),
        };

        var title = new TextBlock
        {
            Text = "更多快捷键",
            FontSize = 11,
            FontWeight = FontWeights.SemiBold,
            Margin = new Thickness(0, 0, 0, 5),
        };
        title.SetResourceReference(TextBlock.ForegroundProperty, "TextPrimaryBrush");

        var panel = new StackPanel { MinWidth = 150 };
        panel.Children.Add(title);
        panel.Children.Add(list);

        var tip = new ToolTip
        {
            Placement = PlacementMode.Top,
            PlacementTarget = MoreHintsButton,
            HorizontalOffset = -150,
            VerticalOffset = -6,
            Padding = new Thickness(10, 8, 10, 8),
            Content = panel,
        };

        if (TryFindResource(typeof(ToolTip)) is Style style)
        {
            tip.Style = style;
        }

        MoreHintsButton.ToolTip = tip;
        MoreHintsButton.Visibility = Visibility.Visible;
    }

    /// <summary>Shows the panel and remembers which window should receive the paste.</summary>
    public void ShowPanel(IntPtr target, bool captureFocus = true)
    {
        // Snapshot the caret before the panel takes the foreground. A re-show after a failed paste
        // keeps the snapshot it was opened with: by then the focus is already our own window.
        if (captureFocus || _target != target)
        {
            _targetFocus = FocusRestore.Capture(target);
        }

        _target = target;
        StatusText.Visibility = Visibility.Collapsed;

        var (targetApp, _) = WindowInfo.Describe(target);
        Log.Info($"Panel shown, target={targetApp ?? "none"}");

        // Reset the search box and filter bar together, then refresh once. Without the flag the
        // two change handlers would each rebuild the whole list.
        _suppressRefresh = true;
        try
        {
            if (!string.IsNullOrEmpty(SearchBox.Text))
            {
                SearchBox.Text = string.Empty;
            }

            // Every invocation starts from the full history, like Win+V.
            if (FilterAll.IsChecked != true)
            {
                FilterAll.IsChecked = true;
            }
        }
        finally
        {
            _suppressRefresh = false;
        }

        RefreshItems();

        // Create the handle first so placement happens while the panel is still invisible.
        var hwnd = new WindowInteropHelper(this).EnsureHandle();
        PlaceOnMonitor(hwnd);

        Show();

        // Windows may refuse the activation; force it so the panel can take key input.
        WindowActivation.ForceForeground(hwnd);
        Activate();
        SearchBox.Focus();
        Keyboard.Focus(SearchBox);

        // Every invocation starts at the top of what is visible: the first pinned entry while the
        // block is open, the newest unpinned one while it is folded.
        if (_rows.Count > 0)
        {
            ItemList.SelectedIndex = DefaultSelectionIndex();
            ItemList.ScrollIntoView(ItemList.SelectedItem);
        }
        else
        {
            ItemList.SelectedIndex = -1;
        }

        // The pointer starts unarmed: whichever row the cursor landed on only takes over once it moves.
        _showPointer = Mouse.GetPosition(this);
        _pointerArmed = false;

        AnimateIn();
    }

    /// <summary>
    /// Hides the panel. <paramref name="returnFocus"/> hands the foreground and the caret back to
    /// the window the panel was opened over, which is what dismissing it with Esc should do.
    /// </summary>
    public void HidePanel(bool returnFocus = false)
    {
        HideRowTip();
        SaveGeometry();
        Hide();

        if (returnFocus && _target != IntPtr.Zero)
        {
            _targetFocus?.Restore(_target);
        }
    }

    /// <summary>
    /// Hidden is the normal state of a tray app, and the rows are a preview nobody is looking at:
    /// each one keeps a preview-sized text, an optional decoded thumbnail and, if it was hovered,
    /// an 800px preview. Dropping them on hide returns that memory; opening again rebuilds from
    /// the store, which costs a few milliseconds.
    /// </summary>
    private void OnIsVisibleChanged(object? sender, DependencyPropertyChangedEventArgs e)
    {
        if (IsVisible)
        {
            return;
        }

        _tipDelay.Stop();
        _searchDelay.Stop();
        HideRowTip();
        _pendingRow = null;
        _pendingAnchor = null;
        var released = _rows.Count;
        _rows.Clear();

        // The tip holds the last decoded preview, and the preview cache holds a handful more;
        // both would survive the cleared rows.
        TipImage.Source = null;
        ItemRow.ClearPreviewCache();
        Log.Info($"Panel hidden, released {released} rows");

        // The panel may stay closed for hours, so ask for the memory now rather than leaving it
        // to whenever the next natural collection happens. Forced, because Optimized is free to
        // decide a collection is not worth it; non-blocking, because hiding must stay instant.
        GC.Collect(GC.MaxGeneration, GCCollectionMode.Forced, blocking: false);
    }

    public void SetStatus(string message, bool warning = false)
    {
        StatusText.Text = message;
        StatusText.SetResourceReference(
            TextBlock.ForegroundProperty, warning ? "WarningBrush" : "TextPrimaryBrush");
        StatusText.Visibility = Visibility.Visible;
    }

    /// <summary>Reloads the list from the store, keeping the current selection when possible.</summary>
    public void RefreshItems()
    {
        if (!_ready)
        {
            return;
        }

        // Any explicit refresh already sees the latest search text, so a pending debounce would
        // only do the same work a second time.
        _searchDelay.Stop();

        var previousId = (ItemList.SelectedItem as ItemRow)?.Item.Id;
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

        // The sensitive filter shows only the in-memory queue; querying the database for it used
        // to be thrown away.
        IReadOnlyList<ClipItem> stored = _sensitiveOnly
            ? []
            : _store.QueryForList(SearchBox.Text, _filter, MaxRows, _linksOnly);
        var sensitive = _queue.Query(SearchBox.Text, _filter, _linksOnly, now);

        // Pinned entries stay on top; everything else, sensitive or not, is one time flow. Folded,
        // the pinned block is simply not part of the list, so the flow starts at the top instead.
        var pinned = stored.Where(item => item.Pinned).ToList();
        var flow = stored.Where(item => !item.Pinned)
            .Concat(sensitive)
            .OrderByDescending(item => item.LastUsedAtMs);

        var visible = (_sensitiveOnly
                ? sensitive
                : (_pinnedExpanded ? pinned.AsEnumerable() : Enumerable.Empty<ClipItem>())
                    .Concat(flow))
            .Take(MaxRows)
            .ToList();

        _pinnedCount = _sensitiveOnly ? 0 : pinned.Count;
        UpdatePinnedToggle();
        UpdateFilterCounts(now);

        // Rebuilding the rows invalidates the container the tip is anchored to.
        HideRowTip();

        _rows.Clear();
        var visiblePinned = visible.Count(item => item.Pinned);
        for (var i = 0; i < visible.Count; i++)
        {
            var item = visible[i];
            _rows.Add(new ItemRow(item)
            {
                ShowPinnedHeader = item.Pinned && i == 0,
                ShowPinnedDivider = item.Pinned && i == visiblePinned - 1 && visible.Count > visiblePinned,
            });
        }

        EmptyHint.Text = _rows.Count == 0 && !_pinnedExpanded && _pinnedCount > 0
            ? "置顶条目已收起，没有其他记录"
            : !string.IsNullOrWhiteSpace(SearchBox.Text)
                ? "没有匹配的记录"
                : _sensitiveOnly
                    ? "暂时没有敏感内容"
                    : _filter is not null
                        ? "这个分类还没有记录"
                        : "还没有记录，复制点什么试试";
        EmptyHint.Visibility = _rows.Count == 0 ? Visibility.Visible : Visibility.Collapsed;

        if (_rows.Count == 0)
        {
            return;
        }

        var restoredIndex = 0;
        if (previousId is { } id)
        {
            for (var i = 0; i < _rows.Count; i++)
            {
                if (_rows[i].Item.Id == id)
                {
                    restoredIndex = i;
                    break;
                }
            }
        }

        ItemList.SelectedIndex = restoredIndex;
        ItemList.ScrollIntoView(ItemList.SelectedItem);
    }

    /// <summary>
    /// Runs a search that is still waiting out its debounce before an action reads the selection.
    /// Without this, typing a query and pressing Enter within the delay would paste the row that
    /// was selected before the query ran.
    /// </summary>
    private void FlushPendingSearch()
    {
        if (!_searchDelay.IsEnabled)
        {
            return;
        }

        _searchDelay.Stop();
        RefreshItems();
    }

    /// <summary>
    /// Where the panel starts: the first pinned entry while the block is open, otherwise the top of
    /// the flow. Pinned rows sort ahead of everything, so an open block normally answers 0 — the
    /// scan is there so a filter or search that hides all of them still lands on a real row.
    /// </summary>
    private int DefaultSelectionIndex()
    {
        if (_pinnedExpanded)
        {
            for (var i = 0; i < _rows.Count; i++)
            {
                if (_rows[i].IsPinned)
                {
                    return i;
                }
            }
        }

        return 0;
    }

    private void OnSourceInitialized(object? sender, EventArgs e)
    {
        var hwnd = new WindowInteropHelper(this).Handle;
        DwmInterop.ApplyRoundedCorners(hwnd);
        ApplyTheme(ThemeManager.IsDark);
    }

    /// <summary>
    /// Re-applies the DWM backdrop for the current theme. Without Mica (older Windows) the
    /// translucent surface would show raw glass, so the panel paints itself opaquely instead.
    /// The brushes stay dynamic references, so a later palette swap still repaints them.
    /// </summary>
    public void ApplyTheme(bool dark)
    {
        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero)
        {
            return;
        }

        var mica = DwmInterop.TryApplyMica(hwnd, dark);
        RootBorder.SetResourceReference(
            BackgroundProperty, mica ? "PanelSurfaceBrush" : "SurfaceBrush");

        Log.Info($"Panel backdrop: {(mica ? "Mica" : "opaque fallback")} ({(dark ? "dark" : "light")})");
    }

    /// <summary>Restores the remembered bounds for this monitor, or centres the panel on it.</summary>
    private void PlaceOnMonitor(IntPtr hwnd)
    {
        _monitor = Monitors.ForWindow(hwnd);
        var scale = _monitor.Scale;

        MaxWidth = _monitor.WorkWidth * 0.7 / scale;
        MaxHeight = _monitor.WorkHeight * 0.7 / scale;
        MinWidth = MinPanelWidth;
        MinHeight = MinPanelHeight;

        var hasSaved = _monitor.Device.Length > 0
            && _settings.Current.PanelGeometry.TryGetValue(_monitor.Device, out var saved)
            && saved.Width >= MinPanelWidth && saved.Height >= MinPanelHeight;

        if (hasSaved)
        {
            var geometry = _settings.Current.PanelGeometry[_monitor.Device];
            Width = Math.Min(geometry.Width / scale, MaxWidth);
            Height = Math.Min(geometry.Height / scale, MaxHeight);
            Left = Clamp(geometry.X / scale, _monitor.WorkX / scale, _monitor.WorkX / scale + MaxWidth - Width);
            Top = Clamp(geometry.Y / scale, _monitor.WorkY / scale, _monitor.WorkY / scale + MaxHeight - Height);
            return;
        }

        Width = Math.Min(DefaultWidth, MaxWidth);
        Height = Math.Min(DefaultHeight, MaxHeight);
        Left = (_monitor.WorkX + (_monitor.WorkWidth - Width * scale) / 2) / scale;
        Top = (_monitor.WorkY + (_monitor.WorkHeight - Height * scale) / 2) / scale;
    }

    private const double DefaultWidth = 420;
    private const double DefaultHeight = 520;

    private static double Clamp(double value, double min, double max) =>
        max < min ? min : Math.Clamp(value, min, max);

    private void SaveGeometry()
    {
        // Started with --silent and quit from the tray: the panel never opened, so there is
        // no monitor and no real bounds to remember. _monitor is a struct, so an unshown
        // panel leaves it at default with a null Device.
        if (string.IsNullOrEmpty(_monitor.Device))
        {
            return;
        }

        var scale = _monitor.Scale;
        _settings.Current.PanelGeometry[_monitor.Device] = new PanelGeometry
        {
            X = Math.Round(Left * scale),
            Y = Math.Round(Top * scale),
            Width = Math.Round(Width * scale),
            Height = Math.Round(Height * scale),
            Dpi = _monitor.Dpi,
        };

        _settings.Save();
    }

    private void AnimateIn()
    {
        RootBorder.BeginAnimation(OpacityProperty, null);
        PanelOffset.BeginAnimation(TranslateTransform.YProperty, null);

        RootBorder.Opacity = 0;
        PanelOffset.Y = 8;

        var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
        RootBorder.BeginAnimation(
            OpacityProperty,
            new DoubleAnimation(0, 1, PanelAnimation) { EasingFunction = ease });
        PanelOffset.BeginAnimation(
            TranslateTransform.YProperty,
            new DoubleAnimation(8, 0, PanelAnimation) { EasingFunction = ease });
    }

    private void PasteSelected(bool plainText = false)
    {
        if (ItemList.SelectedItem is not ItemRow row)
        {
            return;
        }

        var item = row.Item;

        // Rows hold a preview-sized copy of the text, so pasting has to read the full row back.
        // The copy in the panel is enough for the preview and the tip, not for the clipboard.
        if (!item.IsSensitive)
        {
            var stored = _store.GetById(item.Id);
            if (stored is null)
            {
                SetStatus("这条记录已经不存在了", warning: true);
                RefreshItems();
                return;
            }

            item = stored;
            _store.Touch(item.Id, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
        }

        _suppressDeactivate = true;
        HideRowTip();
        SaveGeometry();
        Hide();

        var payload = item.ToPastePayload(plainText);
        if (payload.ImagePng is { Length: > 0 } png)
        {
            // Chromium-based apps ignore the raw PNG clipboard format; hand them DIB pixels too.
            payload = payload.WithDib(DibConverter.FromPng(png));
        }

        var result = PasteInvoker.Paste(payload, _target, _targetFocus is null ? null : () => _targetFocus.Restore(_target));

        if (result.Outcome != PasteOutcome.Sent)
        {
            Log.Warn($"Paste not delivered: {result.Reason}");
            // Nothing was typed into the target, so bring the panel back with the reason, and keep
            // the failed entry selected so retrying does not require finding it again.
            ShowPanel(_target, captureFocus: false);
            SelectItemById(item.Id);
            SetStatus(result.Reason ?? "内容已复制到剪贴板", warning: true);
        }

        _suppressDeactivate = false;
    }

    private void MoveSelection(int delta)
    {
        FlushPendingSearch();

        if (_rows.Count == 0)
        {
            return;
        }

        SelectIndex(ItemList.SelectedIndex + delta);
    }

    /// <summary>Moves roughly one viewport; PageUp/PageDown are expected in any keyboard-first list.</summary>
    private void MovePage(int direction)
    {
        FlushPendingSearch();

        if (_rows.Count == 0)
        {
            return;
        }

        if (ItemList.SelectedIndex < 0)
        {
            SelectIndex(0);
            return;
        }

        var page = Math.Max(1, (int)(ItemList.ActualHeight / RowHeight));
        SelectIndex(ItemList.SelectedIndex + direction * page);
    }

    private void MoveToBoundary(bool end)
    {
        FlushPendingSearch();

        if (_rows.Count == 0)
        {
            return;
        }

        SelectIndex(end ? _rows.Count - 1 : 0);
    }

    private void SelectIndex(int index)
    {
        if (_rows.Count == 0)
        {
            return;
        }

        ItemList.SelectedIndex = Math.Clamp(index, 0, _rows.Count - 1);
        ItemList.ScrollIntoView(ItemList.SelectedItem);
        UpdateTipForSelection();
    }

    private void TogglePinSelected()
    {
        FlushPendingSearch();

        if (ItemList.SelectedItem is not ItemRow row)
        {
            return;
        }

        if (row.Item.IsSensitive)
        {
            SetStatus("敏感内容只留在内存里，不能置顶", warning: true);
            return;
        }

        var pinning = !row.Item.Pinned;

        _store.SetPinned(row.Item.Id, pinning, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());

        // Pinning into a folded block would make the row disappear under the cursor; open the block
        // so the result is visible, which also re-selects the row where it now sits, on top.
        if (pinning && !_pinnedExpanded)
        {
            SetPinnedExpanded(true);
            return;
        }

        RefreshItems();

        if (!pinning)
        {
            SelectPinnedOrFirst();
        }
    }

    private void PinnedToggle_Click(object sender, RoutedEventArgs e)
    {
        // The click must not fall through to the window's drag handling.
        e.Handled = true;
        SetPinnedExpanded(!_pinnedExpanded);
    }

    /// <summary>
    /// Opens or folds the pinned block and remembers the choice in settings, so the next panel —
    /// this session, or after a reboot — comes back in the same shape.
    /// </summary>
    private void SetPinnedExpanded(bool expanded)
    {
        _pinnedExpanded = expanded;

        if (_settings.Current.PinnedExpanded != expanded)
        {
            _settings.Current.PinnedExpanded = expanded;
            _settings.Save();
        }

        RefreshItems();

        // The block just appeared or vanished, so the remembered row means little now: start from
        // the top of whatever is visible.
        if (_rows.Count > 0)
        {
            ItemList.SelectedIndex = DefaultSelectionIndex();
            ItemList.ScrollIntoView(ItemList.SelectedItem);
        }

        Log.Info(expanded ? "Pinned block expanded" : "Pinned block collapsed");
    }

    /// <summary>
    /// Keeps the toggle in step with the block it controls: the chevron points down while open and
    /// right while folded, and the count says how many pinned rows are on offer or held back.
    /// </summary>
    private void UpdatePinnedToggle()
    {
        // Folded with something inside is the one state worth pointing at.
        var holdingBack = !_pinnedExpanded && _pinnedCount > 0;

        PinnedCountText.Text = _pinnedCount.ToString(CultureInfo.CurrentCulture);
        PinnedCountBadge.Visibility = _pinnedCount > 0 ? Visibility.Visible : Visibility.Collapsed;

        // With nothing pinned the toggle only folds an empty section; keep the filter bar quiet.
        PinnedToggle.Visibility = _pinnedCount > 0 ? Visibility.Visible : Visibility.Collapsed;

        // Both states share the same tinted capsule and accent digit; only the outline changes, so
        // the badge never shifts size or weight. While the rows are on screen it is flat; once they
        // are stowed away the accent ring says "there is something folded in here". The border is
        // always 1px thick (transparent when flat) to keep the box from growing by two pixels.
        PinnedCountBadge.SetResourceReference(Border.BackgroundProperty, "PinnedRowBrush");
        if (holdingBack)
        {
            PinnedCountBadge.SetResourceReference(Border.BorderBrushProperty, "AccentBrush");
        }
        else
        {
            PinnedCountBadge.ClearValue(Border.BorderBrushProperty);
        }

        PinnedCountText.SetResourceReference(TextBlock.ForegroundProperty, "AccentBrush");

        PinnedChevron.Text = _pinnedExpanded ? "\uE70D" : "\uE76C";
        PinnedToggle.ToolTip = _pinnedExpanded ? "收起置顶条目" : "展开置顶条目";

        // Same cue for the label: it steps up to primary text while it is holding rows back.
        PinnedLabel.SetResourceReference(
            TextBlock.ForegroundProperty, holdingBack ? "TextPrimaryBrush" : "TextSecondaryBrush");
    }

    /// <summary>
    /// Totals shown beside each filter tab. They describe the whole history, not the current
    /// search: a search that narrows the list should not make the tabs look empty.
    /// </summary>
    private void UpdateFilterCounts(long now)
    {
        var stored = _store.CountByCategory();
        var sensitive = _queue.Query(null, null, false, now);

        var sensitiveText = sensitive.Count(item => item.Type == ClipType.Text);
        var sensitiveLinks = sensitive.Count(item => item.IsLink);
        var sensitiveImages = sensitive.Count(item => item.Type == ClipType.Image);
        var sensitiveFiles = sensitive.Count(item => item.Type == ClipType.File);

        SetFilterCount(FilterAllCount, stored.Total + sensitive.Count);
        SetFilterCount(FilterTextCount, stored.Text + sensitiveText);
        SetFilterCount(FilterLinkCount, stored.Links + sensitiveLinks);
        SetFilterCount(FilterImageCount, stored.Images + sensitiveImages);
        SetFilterCount(FilterFileCount, stored.Files + sensitiveFiles);
        SetFilterCount(FilterSensitiveCount, sensitive.Count);
    }

    private static void SetFilterCount(TextBlock target, int value) =>
        target.Text = value > 99 ? "99+" : value.ToString(CultureInfo.CurrentCulture);

    /// <summary>
    /// After unpinning, the item drops out of the pinned block and lands somewhere in the time
    /// flow; following it would throw the selection far down the list. Stay in the pinned block
    /// instead, and once it is empty fall back to the first row below it.
    /// </summary>
    private void SelectPinnedOrFirst()
    {
        if (_rows.Count == 0)
        {
            return;
        }

        var target = _rows.FirstOrDefault(candidate => candidate.IsPinned);
        if (target is not null)
        {
            ItemList.SelectedItem = target;
        }
        else
        {
            ItemList.SelectedIndex = 0;
        }

        ItemList.ScrollIntoView(ItemList.SelectedItem);
    }

    /// <summary>Selects a row by id after a failure re-show, without disturbing the list order.</summary>
    private void SelectItemById(long id)
    {
        for (var i = 0; i < _rows.Count; i++)
        {
            if (_rows[i].Item.Id == id)
            {
                ItemList.SelectedIndex = i;
                ItemList.ScrollIntoView(_rows[i]);
                return;
            }
        }
    }

    private void DeleteSelected()
    {
        FlushPendingSearch();

        if (ItemList.SelectedItem is not ItemRow row)
        {
            return;
        }

        var index = ItemList.SelectedIndex;
        if (row.Item.IsSensitive)
        {
            _queue.Delete(row.Item.Id);
            Log.Info($"Deleted sensitive item #{row.Item.Id}");
        }
        else
        {
            _store.Delete(row.Item.Id);
            Log.Info($"Deleted item #{row.Item.Id}");
        }

        RefreshItems();

        if (_rows.Count > 0)
        {
            ItemList.SelectedIndex = Math.Clamp(index, 0, _rows.Count - 1);
            ItemList.ScrollIntoView(ItemList.SelectedItem);
        }
    }

    /// <summary>
    /// Edits the text of the selected item. Images and files have no editor in this version,
    /// matching the plan's "no image or rich text editing" scope.
    /// </summary>
    private void EditSelected()
    {
        FlushPendingSearch();

        if (ItemList.SelectedItem is not ItemRow row)
        {
            return;
        }

        if (row.Item.IsSensitive)
        {
            SetStatus("敏感内容只留在内存里，不能编辑", warning: true);
            return;
        }

        if (row.Item.Type != ClipType.Text)
        {
            SetStatus("只有文本条目可以编辑", warning: true);
            return;
        }

        // Same reason as pasting: the row only carries a preview, so edit the stored text.
        var stored = _store.GetById(row.Item.Id);
        if (stored is null)
        {
            SetStatus("这条记录已经不存在了", warning: true);
            RefreshItems();
            return;
        }

        // The dialog deactivates this window; without the flag the panel would hide behind it.
        var dialog = new EditWindow(stored.Text ?? string.Empty);
        if (ShowDialogSuppressed(dialog) != true || dialog.EditedText == (stored.Text ?? string.Empty))
        {
            return;
        }

        var hash = ClipPayload.ForText(dialog.EditedText).ContentHash;
        if (!_store.UpdateText(
                stored.Id,
                dialog.EditedText,
                hash,
                DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()))
        {
            SetStatus("相同内容已经存在，这次修改没有保存", warning: true);
            return;
        }

        RefreshItems();
    }

    private void CycleFilter(int delta)
    {
        var chips = new[] { FilterAll, FilterText, FilterLink, FilterImage, FilterFile, FilterSensitive };
        var current = Array.FindIndex(chips, chip => chip.IsChecked == true);
        var next = ((current < 0 ? 0 : current) + delta + chips.Length) % chips.Length;
        chips[next].IsChecked = true;
    }

    private void FilterChip_Checked(object sender, RoutedEventArgs e)
    {
        if (!_ready || sender is not RadioButton { Tag: string tag })
        {
            return;
        }

        _filter = tag switch
        {
            "text" or "link" => ClipType.Text,
            "image" => ClipType.Image,
            "file" => ClipType.File,
            _ => null,
        };
        _linksOnly = tag == "link";
        _sensitiveOnly = tag == "sensitive";

        if (!_suppressRefresh)
        {
            RefreshItems();
        }
    }

    private void OnPreviewKeyDown(object sender, KeyEventArgs e)
    {
        // Alt turns the real key into SystemKey, which is what carries the key code.
        var key = e.Key == Key.System ? e.SystemKey : e.Key;
        var modifiers = ToHotkeyModifiers(Keyboard.Modifiers);

        switch (key)
        {
            // Navigation and dismissal are not configurable: they are how the panel works rather
            // than what it does, and rebinding them would only strand the user.
            case Key.Escape:
                if (!string.IsNullOrEmpty(SearchBox.Text))
                {
                    SearchBox.Text = string.Empty;
                }
                else
                {
                    HidePanel(returnFocus: true);
                }

                e.Handled = true;
                return;

            case Key.Down when SearchBox.IsKeyboardFocusWithin:
                MoveSelection(1);
                e.Handled = true;
                return;

            case Key.Up when SearchBox.IsKeyboardFocusWithin:
                MoveSelection(-1);
                e.Handled = true;
                return;

            case Key.PageDown when SearchBox.IsKeyboardFocusWithin:
                MovePage(1);
                e.Handled = true;
                return;

            case Key.PageUp when SearchBox.IsKeyboardFocusWithin:
                MovePage(-1);
                e.Handled = true;
                return;

            // Home/End belong to the caret while a query is being edited; with an empty search
            // box there is no caret position to move, so they jump through the list instead.
            case Key.Home when SearchBox.IsKeyboardFocusWithin
                && SearchBox.Text.Length == 0
                && modifiers == HotkeyModifiers.None:
                MoveToBoundary(end: false);
                e.Handled = true;
                return;

            case Key.End when SearchBox.IsKeyboardFocusWithin
                && SearchBox.Text.Length == 0
                && modifiers == HotkeyModifiers.None:
                MoveToBoundary(end: true);
                e.Handled = true;
                return;
        }

        var action = MatchAction(key, modifiers);
        if (action is null)
        {
            return;
        }

        e.Handled = true;

        switch (action.Value)
        {
            case HotkeyAction.FocusSearch:
                SearchBox.Focus();
                SearchBox.SelectAll();
                break;

            case HotkeyAction.Paste:
                FlushPendingSearch();
                PasteSelected();
                break;

            case HotkeyAction.PastePlain:
                FlushPendingSearch();
                PasteSelected(plainText: true);
                break;

            case HotkeyAction.Delete:
                // While the search box has text, Delete belongs to the text field.
                if (!SearchBox.IsKeyboardFocusWithin || SearchBox.Text.Length == 0)
                {
                    DeleteSelected();
                }
                else
                {
                    e.Handled = false;
                }

                break;

            case HotkeyAction.Edit:
                EditSelected();
                break;

            case HotkeyAction.Pin:
                TogglePinSelected();
                break;

            case HotkeyAction.CycleFilter:
                // Ctrl+Shift+Tab walks the filter bar backwards; keep that even when the forward
                // gesture carries a Shift of its own.
                var backwards = !_hotkeys[HotkeyAction.CycleFilter].Modifiers.HasFlag(HotkeyModifiers.Shift)
                    && modifiers.HasFlag(HotkeyModifiers.Shift);
                CycleFilter(backwards ? -1 : 1);
                break;

            case HotkeyAction.ClearHistory:
                ClearHistoryRequested?.Invoke();
                break;
        }
    }

    /// <summary>Finds the action bound to a keystroke, if any.</summary>
    private HotkeyAction? MatchAction(Key key, HotkeyModifiers modifiers)
    {
        var virtualKey = KeyInterop.VirtualKeyFromKey(key);

        foreach (var (action, gesture) in _hotkeys)
        {
            if (Hotkeys.Matches(gesture, virtualKey, modifiers))
            {
                return action;
            }
        }

        // The reverse filter gesture is derived rather than configurable.
        if (_hotkeys[HotkeyAction.CycleFilter] is var filter
            && !filter.Modifiers.HasFlag(HotkeyModifiers.Shift)
            && Hotkeys.Matches(filter, virtualKey, modifiers & ~HotkeyModifiers.Shift)
            && modifiers.HasFlag(HotkeyModifiers.Shift))
        {
            return HotkeyAction.CycleFilter;
        }

        return null;
    }

    private static HotkeyModifiers ToHotkeyModifiers(ModifierKeys keys)
    {
        var modifiers = HotkeyModifiers.None;
        if (keys.HasFlag(ModifierKeys.Control))
        {
            modifiers |= HotkeyModifiers.Control;
        }

        if (keys.HasFlag(ModifierKeys.Shift))
        {
            modifiers |= HotkeyModifiers.Shift;
        }

        if (keys.HasFlag(ModifierKeys.Alt))
        {
            modifiers |= HotkeyModifiers.Alt;
        }

        if (keys.HasFlag(ModifierKeys.Windows))
        {
            modifiers |= HotkeyModifiers.Win;
        }

        return modifiers;
    }

    private void OnDeactivated(object? sender, EventArgs e)
    {
        if (_suppressDeactivate || !IsVisible)
        {
            return;
        }

        // A freshly shown window can raise Deactivated before it gains activation;
        // re-check on the dispatcher instead of hiding immediately.
        Dispatcher.BeginInvoke(new Action(() =>
        {
            if (!_suppressDeactivate && IsVisible && !IsActive)
            {
                HidePanel();
            }
        }), DispatcherPriority.Background);
    }

    /// <summary>
    /// Waits for the typing to pause before querying. The lookup is a full-text LIKE scan, so
    /// running it per keystroke makes a long history feel sticky.
    /// </summary>
    private void SearchBox_TextChanged(object sender, TextChangedEventArgs e)
    {
        if (!_ready || _suppressRefresh)
        {
            return;
        }

        _searchDelay.Stop();
        _searchDelay.Start();
    }

    private void OnSearchDelayElapsed(object? sender, EventArgs e)
    {
        _searchDelay.Stop();
        RefreshItems();
    }

    private void ClearSearchButton_Click(object sender, RoutedEventArgs e)
    {
        SearchBox.Text = string.Empty;
        RefreshItems();
        SearchBox.Focus();
    }

    /// <summary>
    /// Pointer over the list: show the preview for the row under the cursor, after a short delay so
    /// sweeping across rows does not strobe. Moving onto a row with nothing to preview closes the
    /// tip at once instead of leaving the previous row's preview on screen.
    /// </summary>
    private void ItemList_MouseMove(object sender, MouseEventArgs e)
    {
        SelectRowUnderPointer(e);

        if (!IsInsideCard(e.OriginalSource as DependencyObject))
        {
            HideRowTip();
            return;
        }

        if (ItemsControl.ContainerFromElement(ItemList, e.OriginalSource as DependencyObject) is FrameworkElement container &&
            container.DataContext is ItemRow row)
        {
            if (ReferenceEquals(container, _tipAnchor) || ReferenceEquals(container, _pendingAnchor))
            {
                return;
            }

            if (NeedsTip(row, container))
            {
                _pendingRow = row;
                _pendingAnchor = container;
                _tipDelay.Stop();
                _tipDelay.Start();
            }
            else
            {
                HideRowTip();
            }

            return;
        }

        HideRowTip();
    }

    private void ItemList_MouseLeave(object sender, MouseEventArgs e) => HideRowTip();

    /// <summary>
    /// The pointer drives the selection, so both hands light up a row the same way and Enter always
    /// pastes the row that is highlighted. Ignored until the pointer has moved away from where the
    /// panel appeared, otherwise a panel popping open under the cursor would silently override the
    /// remembered landing row before the user has done anything.
    /// </summary>
    private void SelectRowUnderPointer(MouseEventArgs e)
    {
        var position = e.GetPosition(this);

        if (!_pointerArmed)
        {
            if (Math.Abs(position.X - _showPointer.X) < PointerArmDistance &&
                Math.Abs(position.Y - _showPointer.Y) < PointerArmDistance)
            {
                return;
            }

            _pointerArmed = true;
        }

        if (Environment.TickCount64 - _lastScrollTicks < ScrollSettleMs)
        {
            return;
        }

        if (IsInsideCard(e.OriginalSource as DependencyObject)
            && ItemsControl.ContainerFromElement(ItemList, e.OriginalSource as DependencyObject) is ListBoxItem container
            && !container.IsSelected)
        {
            container.IsSelected = true;
        }
    }

    /// <summary>Row containers move under the tip while scrolling, so the tip would drift: drop it.</summary>
    private void ItemList_ScrollChanged(object sender, ScrollChangedEventArgs e)
    {
        HideRowTip();

        // Scrolling drags rows underneath a stationary pointer, which the hit test reports as a
        // pointer move. Selection must not chase the wheel, so it sits out the rest of the gesture.
        _lastScrollTicks = Environment.TickCount64;
    }

    private void OnTipDelayElapsed(object? sender, EventArgs e)
    {
        _tipDelay.Stop();

        if (_pendingRow is { } row && _pendingAnchor is { } anchor)
        {
            ShowRowTip(row, anchor);
        }
    }

    /// <summary>Keyboard navigation jumps the selection, so the tip follows it without the delay.</summary>
    private void UpdateTipForSelection()
    {
        if (ItemList.SelectedItem is not ItemRow row)
        {
            HideRowTip();
            return;
        }

        // A row that was only just scrolled into view has no container until layout runs.
        ItemList.UpdateLayout();

        if (ItemList.ItemContainerGenerator.ContainerFromItem(row) is FrameworkElement container &&
            NeedsTip(row, container))
        {
            ShowRowTip(row, container);
        }
        else
        {
            HideRowTip();
        }
    }

    /// <summary>
    /// A row earns a tip for one of two reasons: it holds an image worth seeing larger, or its text
    /// does not fit in the two lines the row allows.
    /// </summary>
    private bool NeedsTip(ItemRow row, FrameworkElement container)
    {
        if (!_previewTip)
        {
            return false;
        }

        if (row.Thumbnail is not null)
        {
            return true;
        }

        return row.IsPreviewTrimmed || IsTextClipped(FindPreviewText(container));
    }

    private void ShowRowTip(ItemRow row, FrameworkElement anchor)
    {
        _tipDelay.Stop();
        _pendingRow = null;
        _pendingAnchor = null;

        if (!_previewTip)
        {
            return;
        }

        ImageSource? image = row.Thumbnail is null ? null : row.PreviewImage;
        string? text = null;

        if (image is null)
        {
            text = ClipTipText(row.Item.Text);
            if (string.IsNullOrEmpty(text))
            {
                HideRowTip();
                return;
            }
        }

        TipImage.Source = image;
        TipImage.Visibility = image is null ? Visibility.Collapsed : Visibility.Visible;
        TipText.Text = text;
        TipText.Visibility = text is null ? Visibility.Collapsed : Visibility.Visible;

        FitTipToScreen(anchor);

        _tipAnchor = anchor;
        RowTip.IsOpen = true;
    }

    private void HideRowTip()
    {
        _tipDelay.Stop();
        _pendingRow = null;
        _pendingAnchor = null;

        if (RowTip.IsOpen)
        {
            RowTip.IsOpen = false;
        }

        if (_tipAnchor is null)
        {
            return;
        }

        _tipAnchor = null;

        // Drop the decoded pixels with the tip; the row keeps its own cache for the next visit.
        TipImage.Source = null;
        TipText.Text = null;
    }

    /// <summary>
    /// Sizes the tip to the room beside the panel and puts it on the side that has more of that
    /// room. Anchoring to the panel instead of the row keeps the tip outside the panel: anchored to
    /// a row, "place on the left" means "over the list".
    /// </summary>
    private void FitTipToScreen(FrameworkElement anchor)
    {
        var work = SystemParameters.WorkArea;
        var gap = RowTip.HorizontalOffset;
        var right = work.Right - (Left + ActualWidth) - gap;
        var left = Left - work.Left - gap;

        // Right first: it is the side the list reads towards. The left side only wins when the
        // right one is too narrow to be worth it, because flipping sides on a near-tie looks random.
        var useRight = right >= 300 || right >= left;
        var width = Math.Clamp(useRight ? right : left, 240, 520);

        TipImage.MaxWidth = width;
        TipText.MaxWidth = width;

        RowTip.PlacementTarget = this;
        RowTip.Placement = useRight ? PlacementMode.Right : PlacementMode.Left;
        RowTip.VerticalOffset = Math.Max(0, anchor.TranslatePoint(new Point(0, 0), this).Y - 8);
    }

    /// <summary>The row's preview block, found by name because it lives inside the row template.</summary>
    private static TextBlock? FindPreviewText(DependencyObject root)
    {
        var count = VisualTreeHelper.GetChildrenCount(root);
        for (var i = 0; i < count; i++)
        {
            var child = VisualTreeHelper.GetChild(root, i);
            if (child is TextBlock { Name: "PreviewText" } block)
            {
                return block;
            }

            if (FindPreviewText(child) is { } nested)
            {
                return nested;
            }
        }

        return null;
    }

    /// <summary>
    /// Whether the two-line block is actually cutting the entry off. Measured with FormattedText so
    /// the block's own layout is never disturbed; MaxHeight is two lines of LineHeight.
    /// </summary>
    private static bool IsTextClipped(TextBlock? block)
    {
        if (block is null || string.IsNullOrEmpty(block.Text) || block.ActualWidth <= 0)
        {
            return false;
        }

        if (double.IsNaN(block.MaxHeight))
        {
            return false;
        }

        var typeface = new Typeface(block.FontFamily, block.FontStyle, block.FontWeight, block.FontStretch);
        var formatted = new FormattedText(
            block.Text,
            CultureInfo.CurrentUICulture,
            FlowDirection.LeftToRight,
            typeface,
            block.FontSize,
            Brushes.Black,
            VisualTreeHelper.GetDpi(block).PixelsPerDip)
        {
            MaxTextWidth = block.ActualWidth,
        };

        return formatted.Height > block.MaxHeight;
    }

    /// <summary>
    /// Full text for the tip, capped: a pasted log can be megabytes, and a tip nobody can reach the
    /// end of is worse than one that says it stopped.
    /// </summary>
    private static string? ClipTipText(string? text)
    {
        if (string.IsNullOrWhiteSpace(text))
        {
            return null;
        }

        text = text.Trim();
        return text.Length <= TipTextLimit ? text : text[..TipTextLimit] + "\n…（内容过长，已截断）";
    }

    private void PinButton_Click(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is ItemRow row)
        {
            // Same rule as the Ctrl+P path: sensitive entries live in memory only, so there is
            // nothing in the store to pin.
            if (row.Item.IsSensitive)
            {
                SetStatus("敏感内容只留在内存里，不能置顶", warning: true);
            }
            else
            {
                var pinning = !row.Item.Pinned;
                _store.SetPinned(row.Item.Id, pinning, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());

                // Same rule as the keyboard path: a row pinned while the block is folded would
                // vanish, so the block opens and the refresh selects its new place on top.
                if (pinning && !_pinnedExpanded)
                {
                    SetPinnedExpanded(true);
                }
                else
                {
                    RefreshItems();
                }
            }
        }

        e.Handled = true;
    }

    /// <summary>Buttons inside a row (the pin control) must not trigger the row's paste.</summary>
    private static bool IsInsideButton(DependencyObject? node)
    {
        while (node is not null)
        {
            if (node is System.Windows.Controls.Primitives.ButtonBase)
            {
                return true;
            }

            node = node is Visual
                ? VisualTreeHelper.GetParent(node)
                : LogicalTreeHelper.GetParent(node);
        }

        return false;
    }

    /// <summary>
    /// The row template also owns the "置顶" label and the pinned-block divider; clicks there must
    /// not select or paste the card underneath.
    /// </summary>
    private static bool IsInsideCard(DependencyObject? node)
    {
        while (node is not null)
        {
            if (node is FrameworkElement { Name: "RowCard" })
            {
                return true;
            }

            node = node is Visual
                ? VisualTreeHelper.GetParent(node)
                : LogicalTreeHelper.GetParent(node);
        }

        return false;
    }

    private void ItemList_PreviewMouseLeftButtonUp(object sender, MouseButtonEventArgs e)
    {
        if (e.OriginalSource is not DependencyObject source || IsInsideButton(source) || !IsInsideCard(source))
        {
            return;
        }

        if (ItemsControl.ContainerFromElement(ItemList, source) is not ListBoxItem container)
        {
            return;
        }

        if (container.DataContext is not ItemRow row)
        {
            return;
        }

        ItemList.SelectedItem = row;
        PasteSelected();
        e.Handled = true;
    }

    protected override void OnMouseLeftButtonDown(MouseButtonEventArgs e)
    {
        base.OnMouseLeftButtonDown(e);

        if (e.OriginalSource is DependencyObject source &&
            (IsDescendantOf(source, SearchBox) || IsDescendantOf(source, ItemList)))
        {
            return;
        }

        try
        {
            DragMove();
        }
        catch (InvalidOperationException)
        {
            // The button was released before the drag started; harmless.
        }
    }

    protected override void OnClosed(EventArgs e)
    {
        // Nothing about quitting may hinge on geometry: base.OnClosed raises Closed, and that
        // is what shuts the application down.
        _searchDelay.Stop();

        try
        {
            SaveGeometry();
        }
        catch (Exception ex)
        {
            Log.Error("Saving panel geometry failed", ex);
        }

        base.OnClosed(e);
    }

    private static bool IsDescendantOf(DependencyObject? node, DependencyObject ancestor)
    {
        while (node is not null)
        {
            if (ReferenceEquals(node, ancestor))
            {
                return true;
            }

            node = node is Visual
                ? VisualTreeHelper.GetParent(node)
                : LogicalTreeHelper.GetParent(node);
        }

        return false;
    }
}
