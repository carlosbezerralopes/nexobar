using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using NexoBar.Core;
using WidBar.SDK;

namespace NexoBar.Widget;

public sealed class MainPlugin : WidgetPluginBase, IConfigurableWidgetPlugin, IWidgetFlyoutLifecycle
{
    private Grid? preview;
    private readonly WidgetPreviewRenderer renderer = new();
    private PreviewLayoutMeasurement? measurement;
    private bool measurementDirty, measurementCurrent;
    private int generation, layoutRevision;
    private string? layoutShape;
    private event Action? PreviewChanged;
    private TextBlock? flyoutTitle, flyoutState, flyoutNote;
    private string? fallbackNote;
    private DisplaySnapshot? snapshot;
    private DisplaySnapshot? settingsVisualOptions;
    private WidgetInstanceSettings instanceSettings = WidgetInstanceSettings.Parse(null);
    private readonly WidgetAvailabilityPolicy availability = new();
    private readonly DispatcherQueue dispatcher = DispatcherQueue.GetForCurrentThread();
    private readonly DispatcherTimer renderTimer = new() { Interval = TimeSpan.FromSeconds(1) };
    private CancellationTokenSource? polling;
    private Task? pollTask;
    private bool flyoutOpen, disposed, highlightShown, rebuildPending;
    private string? builtKey, previewState;
    private nint guardedWindow;
    private readonly WidgetGroup group;
    private string slotId;
    public MainPlugin() : this(WidgetGroup.All) { }
    public MainPlugin(WidgetGroup group) { this.group = group; slotId = instanceSettings.ResolvedSlot(group); renderer.MenuClosed += MenuClosed; }
    public override string Id => WidgetGroups.PluginId(group);
    // Catalog items are generic slots; the content comes from the NexoBar app.
    public override string Name => "NexoBar · Slot " + WidgetGroups.DefaultSlot(group);
    public override string Version => "0.7.3";
    public override int PreviewLogicalWidth => instanceSettings.EffectiveWidth(snapshot?.WidgetOptions.Width ?? settingsVisualOptions?.WidgetOptions.Width);
    public override int FlyoutWidth => 390;
    public override int FlyoutHeight => 420;
    // Offline is visible with an explanation. Explicitly disabled releases the slot.
    public override bool IsPreviewVisible => availability.IsPreviewVisible;

    public override async Task InitializeAsync(IWidgetContext context)
    {
        instanceSettings = WidgetInstanceSettings.Parse(context.SettingsJson);
        slotId = instanceSettings.ResolvedSlot(group);
        await base.InitializeAsync(context);
        context.PreviewVisibilityChanged += VisibilityChanged;
        renderTimer.Tick += RenderTick;
        SetActive(context.IsPreviewVisible);
    }
    public override UIElement? CreatePreviewContent()
    {
        DisconnectPreview();
        generation++;
        ActivationLog.Write("preview: criado (geração " + generation + ")");
        preview = new Grid { Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent) };
        preview.Loaded += PreviewLoaded; preview.Unloaded += PreviewUnloaded;
        preview.SizeChanged += PreviewSizeChanged; preview.LayoutUpdated += PreviewLayoutUpdated;
        // Stable barrier (the preview grid outlives every rebuild): a right click between cells never leaves the widget.
        preview.AddHandler(UIElement.PointerPressedEvent, new Microsoft.UI.Xaml.Input.PointerEventHandler(SwallowRight), true);
        preview.AddHandler(UIElement.PointerReleasedEvent, new Microsoft.UI.Xaml.Input.PointerEventHandler(SwallowRight), true);
        preview.AddHandler(UIElement.RightTappedEvent, new Microsoft.UI.Xaml.Input.RightTappedEventHandler((_, e) => e.Handled = true), true);
        preview.ContextRequested += (_, e) => e.Handled = true;
        builtKey = null;
        Render();
        return preview;
    }
    private static void SwallowRight(object sender, Microsoft.UI.Xaml.Input.PointerRoutedEventArgs e)
    {
        var point = e.GetCurrentPoint(sender as UIElement);
        if (point.Properties.IsRightButtonPressed || point.Properties.PointerUpdateKind == Microsoft.UI.Input.PointerUpdateKind.RightButtonReleased)
            e.Handled = true;
    }
    private void GuardContextMenu()
    {
        if (guardedWindow != 0 || preview?.XamlRoot?.ContentIslandEnvironment is not { } environment) return;
        try
        {
            nint hwnd = Microsoft.UI.Win32Interop.GetWindowFromWindowId(environment.AppWindowId);
            if (ContextMenuGuard.Attach(hwnd)) guardedWindow = hwnd;
            ActivationLog.Write("guarda do menu de contexto: " + (guardedWindow != 0 ? "ativa" : "falhou"));
        }
        catch (Exception error) { ActivationLog.Write("guarda do menu de contexto: exceção " + AppActivation.Describe(error)); }
    }
    private void MenuClosed()
    {
        if (rebuildPending && !disposed) Render();
    }
    public override UIElement? CreateFlyoutContent()
    {
        // Short fallback flyout: shown for a click outside an indicator, an unavailable widget, or when no delivery route worked.
        var panel = new StackPanel { Padding = new Thickness(20), Spacing = 10 };
        flyoutTitle = Text("", 20); flyoutState = new TextBlock { TextWrapping = TextWrapping.Wrap };
        flyoutNote = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var open = new Button { Content = "Abrir o NexoBar" };
        InputTrace.Attach(open, "flyout abrir");
        var rescue = new ClickRescue(open, "flyout abrir", () => Activate(new AppCommand(AppCommand.Settings, "widgets", slotId)));
        open.Click += (_, _) => { if (!rescue.TakeClick()) return; ActivationLog.Write("flyout abrir: Click"); Activate(new AppCommand(AppCommand.Settings, "widgets", slotId)); };
        panel.Children.Add(flyoutTitle); panel.Children.Add(flyoutState); panel.Children.Add(open); panel.Children.Add(flyoutNote);
        RefreshFlyout();
        return new ScrollViewer { Content = panel, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
    }
    public UIElement? CreateSettingsContent(IWidgetSettingsContext context) => new WidgetSettingsView(context,
        WidgetInstanceSettings.Parse(context.SettingsJson), group, () => settingsVisualOptions,
        slot => DisplayBridge.ReadAsync(slotId: slot), ReadMeasurement, DeliverAsync,
        listener => { PreviewChanged += listener; return () => PreviewChanged -= listener; });
    public override void OnSettingsDraftChanged(string settingsJson)
    {
        // WidBar also calls this with the original JSON on Cancel. Never persist from this callback.
        instanceSettings = WidgetInstanceSettings.Parse(settingsJson);
        string next = instanceSettings.ResolvedSlot(group);
        if (next != slotId) ChangeSlot(next);
        Render(); Context?.RequestPreviewRefresh();
    }
    public void OnFlyoutShown()
    {
        ActivationLog.Write("flyout: aberto");
        flyoutOpen = true;
        SetActive(true);
        RefreshFlyout();
    }
    public void OnFlyoutHidden()
    {
        ActivationLog.Write("flyout: fechado");
        flyoutOpen = false;
        fallbackNote = null;
        SetActive(Context?.IsPreviewVisible ?? false);
    }
    private void VisibilityChanged(object? sender, bool visible)
    {
        ActivationLog.Write("preview: visível=" + visible);
        if (!visible) InvalidateMeasurement(); else measurementDirty = true;
        SetActive(visible || flyoutOpen);
    }
    private string ReadMeasurement() => measurement?.Caption(measurementCurrent &&
        measurement.Generation == generation && measurement.LayoutRevision == layoutRevision) ??
        "Altura do preview ainda não medida. Exiba o widget para conferir o espaço.";
    private void InvalidateMeasurement()
    {
        measurementCurrent = false;
        measurement = measurement?.Invalidate();
        PreviewChanged?.Invoke();
    }
    private void PreviewLoaded(object sender, RoutedEventArgs e) { measurementDirty = true; GuardContextMenu(); }
    private void PreviewUnloaded(object sender, RoutedEventArgs e) => InvalidateMeasurement();
    private void PreviewSizeChanged(object sender, SizeChangedEventArgs e) => measurementDirty = true;
    private void PreviewLayoutUpdated(object? sender, object e)
    {
        if (!measurementDirty || preview is null) return;
        measurementDirty = false;
        bool visible = Context?.IsPreviewVisible == true && snapshot?.WidgetEnabled == true &&
            DisplayBridge.IsFresh(snapshot, DateTimeOffset.UtcNow) && renderer.LineCounts.Count > 0;
        if (!preview.IsLoaded || !visible) { InvalidateMeasurement(); return; }
        var bounds = renderer.Bounds(preview);
        var next = PreviewLayoutMeasurement.Measure(generation, layoutRevision, layoutRevision,
            preview.IsLoaded, visible, preview.ActualWidth, preview.ActualHeight, preview.DesiredSize.Height,
            renderer.RequiredHeight, renderer.LineCounts.Count, renderer.LineCounts.SelectMany(row => row).DefaultIfEmpty(0).Max(),
            renderer.RowGap, bounds.Top, bounds.Bottom, bounds.Compressed);
        if (next.State == PreviewLayoutState.NotMeasured) { InvalidateMeasurement(); return; }
        bool changed = !measurementCurrent || measurement is null ||
            measurement with { MeasuredAt = next.MeasuredAt } != next;
        measurement = next; measurementCurrent = true;
        if (changed) PreviewChanged?.Invoke();
    }
    private void DisconnectPreview()
    {
        if (preview is null) return;
        preview.Loaded -= PreviewLoaded; preview.Unloaded -= PreviewUnloaded;
        preview.SizeChanged -= PreviewSizeChanged; preview.LayoutUpdated -= PreviewLayoutUpdated;
        renderer.Clear();
        InvalidateMeasurement();
    }
    private void SetActive(bool active)
    {
        if (disposed) return;
        // A host may hide the disabled slot (including while a flyout closes).
        // Preserve the availability probe so the main application's next enable can restore it.
        active |= availability.KeepAvailabilityProbe;
        if (active)
        {
            if (polling is not null) return;
            polling = new CancellationTokenSource();
            pollTask = PollAsync(polling.Token, slotId);
        }
        else
        {
            polling?.Cancel();
            polling?.Dispose();
            polling = null;
            renderTimer.Stop();
            snapshot = null;
            InvalidateMeasurement();
            renderer.Clear();
            preview?.Children.Clear();
        }
    }
    // The poll task owns one slot; a slot change restarts it so a late frame of the old slot is never shown.
    private void ChangeSlot(string next)
    {
        slotId = next;
        snapshot = null; settingsVisualOptions = null;
        if (polling is null) return;
        polling.Cancel(); polling.Dispose();
        polling = new CancellationTokenSource();
        pollTask = PollAsync(polling.Token, slotId);
    }
    private async Task<DisplaySnapshot?> ReadFrameAsync(string slot, CancellationToken token)
    {
        // Ephemeral, read-only connections. Never launches the main app or an AI client.
        var frame = await DisplayBridge.ReadAsync(token, slotId: slot).ConfigureAwait(false);
        if (WidgetFrames.Accepts(frame, slot) || token.IsCancellationRequested) return WidgetFrames.Accepts(frame, slot) ? frame : null;
        // Only an app without slots answers on the legacy channel without a slot id; a slot-aware app is simply offline for this slot.
        return WidgetFrames.FromLegacy(await DisplayBridge.ReadAsync(token).ConfigureAwait(false), group);
    }
    private async Task PollAsync(CancellationToken token, string slot)
    {
        try
        {
            while (!token.IsCancellationRequested)
            {
                var next = await ReadFrameAsync(slot, token).ConfigureAwait(false);
                if (token.IsCancellationRequested) break;
                dispatcher.TryEnqueue(() => {
                    if (disposed || token.IsCancellationRequested) return;
                    int previousWidth = PreviewLogicalWidth;
                    bool previousVisibility = IsPreviewVisible;
                    snapshot = next;
                    if (next is not null) settingsVisualOptions = next with { Indicators = next.Indicators.Select(item =>
                        item with { Reading = PresentationDemo.Reading(item.Id, item.Label) }).ToArray() };
                    availability.Observe(next?.WidgetEnabled);
                    if (next?.WidgetEnabled == true) renderTimer.Start(); else renderTimer.Stop();
                    Render();
                    if (previousWidth != PreviewLogicalWidth || previousVisibility != IsPreviewVisible)
                    {
                        ActivationLog.Write("preview: refresh pedido (largura " + previousWidth + "→" + PreviewLogicalWidth + ", visível " + previousVisibility + "→" + IsPreviewVisible + ")");
                        Context?.RequestPreviewRefresh();
                    }
                });
                // Remains only a low-cost availability probe when disabled; no pipe remains open.
                await Task.Delay(TimeSpan.FromSeconds(3), token).ConfigureAwait(false);
            }
        }
        catch (OperationCanceledException) { }
    }
    private void RenderTick(object? sender, object e)
    {
        var now = DateTimeOffset.UtcNow;
        bool changed = false;
        if (snapshot is not null && !DisplayBridge.IsFresh(snapshot, now))
        {
            int width = PreviewLogicalWidth;
            snapshot = null;
            changed = true;
            if (width != PreviewLogicalWidth) { ActivationLog.Write("preview: refresh pedido (quadro vencido, largura " + width + "→" + PreviewLogicalWidth + ")"); Context?.RequestPreviewRefresh(); }
        }
        if ((WidgetFrames.HighlightLabel(snapshot, now) is not null) != highlightShown) changed = true;
        if (changed) Render();
        else
        {
            if (snapshot is { WidgetEnabled: true } current) renderer.UpdateText(instanceSettings, current, now);
        }
    }
    private IReadOnlyList<WidgetCell<DisplayIndicator>> VisibleCells() => snapshot is { WidgetEnabled: true } value &&
        DisplayBridge.IsFresh(value, DateTimeOffset.UtcNow) ?
        WidgetPaging.LayoutPage(value.Indicators, x => x.Id, 0, value.WidgetOptions.ItemsPerPage,
            value.WidgetOptions.Layout, value.WidgetOptions.Placements) : [];
    private static TextBlock Text(string value, double fontSize = 12) => new() {
        Text = value, FontSize = fontSize, TextTrimming = TextTrimming.CharacterEllipsis,
        VerticalAlignment = VerticalAlignment.Center
    };
    private void Render()
    {
        if (preview is not null)
        {
            var cells = VisibleCells();
            string shape = System.Text.Json.JsonSerializer.Serialize(new {
                Options = snapshot is null ? null : snapshot.WidgetOptions with { HighlightUntil = null }, snapshot?.MemoryNominal, snapshot?.StackedQuotas,
                snapshot?.DetailedCountdown, snapshot?.ShowQuotaReset, snapshot?.GpuMemory, ShowNames = instanceSettings.ShowNamesFor(snapshot?.WidgetOptions.ShowNames),
                Width = PreviewLogicalWidth,
                Cells = cells.Select(cell => new { cell.Row, cell.Column, cell.Item.Id, cell.Item.Label, cell.Item.ShowTemperature,
                    Lines = cell.Item.Reading.Windows?.Count(window => window.AccountWindow) ?? 1 }) });
            if (layoutShape != shape) { layoutRevision++; layoutShape = shape; InvalidateMeasurement(); }
            measurementCurrent = false;
            var now = DateTimeOffset.UtcNow;
            string? highlight = WidgetFrames.HighlightLabel(snapshot, now);
            highlightShown = highlight is not null;
            if (IsPreviewVisible && snapshot is { WidgetEnabled: true } value && cells.Count > 0)
            {
                // Rebuild only when the cells change. A rebuild closes an open menu, so it waits for the menu to close.
                string key = shape + "\n" + slotId + "\n" + highlight;
                bool same = builtKey == key && renderer.HasBlocks;
                if (same && renderer.Refresh(cells, instanceSettings, value, now)) rebuildPending = false;
                else if (renderer.MenuOpen) rebuildPending = true;
                else
                {
                    renderer.Build(preview, cells, instanceSettings, value, now, Activate, slotId, highlight: highlight);
                    builtKey = key; rebuildPending = false;
                    previewState = null; NotePreview("células reconstruídas (" + cells.Count + ")");
                }
            }
            else if (renderer.MenuOpen) rebuildPending = true;
            else
            {
                builtKey = null; rebuildPending = false;
                renderer.Clear();
                preview.Children.Clear(); preview.RowDefinitions.Clear(); preview.ColumnDefinitions.Clear();
                if (IsPreviewVisible) preview.Children.Add(Text(DisplayBridge.IsFresh(snapshot, now) ? WidgetFrames.EmptyText(snapshot) ?? "NexoBar · indisponível" : "NexoBar · indisponível"));
                NotePreview(snapshot is null ? "indisponível (sem quadro)" : "sem células");
                InvalidateMeasurement();
            }
            measurementDirty = true;
        }
        PreviewChanged?.Invoke();
        RefreshFlyout();
    }
    // Logs only changes of what the preview shows, never each poll.
    private void NotePreview(string state)
    {
        if (previewState == state) return;
        previewState = state;
        ActivationLog.Write("preview: " + state);
    }
    private void RefreshFlyout()
    {
        if (flyoutTitle is null || flyoutState is null || flyoutNote is null) return;
        flyoutTitle.Text = WidgetFrames.SlotLabel(snapshot, slotId);
        flyoutState.Text = DisplayBridge.IsFresh(snapshot, DateTimeOffset.UtcNow) && snapshot!.WidgetEnabled ? "Conectado ao NexoBar." : "Abra o NexoBar para ver as leituras";
        flyoutNote.Text = fallbackNote ?? "";
    }
    // Only a user click reaches the app. The periodic read never activates anything.
    [System.Runtime.InteropServices.DllImport("user32.dll")] [return: System.Runtime.InteropServices.MarshalAs(System.Runtime.InteropServices.UnmanagedType.Bool)]
    private static extern bool AllowSetForegroundWindow(int processId);
    private Task<ActivationRoute> DeliverCoreAsync(AppCommand command)
    {
        ActivationLog.Write("clique: slot " + slotId + ", comando " + command.ToUri());
        return AppActivation.DeliverAsync(command,
            // The process that received the click may give the foreground right to the app it just reached.
            cmd => AppCommandClient.SendAsync(cmd, isolationKey: null, connectTimeout: TimeSpan.FromMilliseconds(300), onServerProcess: pid => AllowSetForegroundWindow(pid)),
            uri => AppActivation.LaunchInstalled(uri, ActivationLog.Write), ActivationLog.Write);
    }
    private async Task<string?> DeliverAsync(AppCommand command)
    {
        try
        {
            var route = await DeliverCoreAsync(command);
            ActivationLog.Write("rota final: " + route);
            return route == ActivationRoute.Fallback ? AppActivation.FallbackText : null;
        }
        catch (Exception error) { ActivationLog.Write("entrega: exceção " + AppActivation.Describe(error)); return AppActivation.FallbackText; }
    }
    private async void Activate(AppCommand command)
    {
        try
        {
            fallbackNote = await DeliverAsync(command);
            if (fallbackNote is null) return;
            RefreshFlyout();
            Context?.RequestOpenFlyout();
        }
        catch (Exception) { }
    }
    public override async ValueTask DisposeAsync()
    {
        disposed = true;
        if (Context is not null) Context.PreviewVisibilityChanged -= VisibilityChanged;
        renderTimer.Stop(); renderTimer.Tick -= RenderTick;
        renderer.MenuClosed -= MenuClosed;
        if (guardedWindow != 0) { ContextMenuGuard.Detach(guardedWindow); guardedWindow = 0; }
        polling?.Cancel();
        // Stay on the UI thread: the rest of the dispose touches XAML elements.
        if (pollTask is not null) await pollTask;
        polling?.Dispose(); polling = null;
        DisconnectPreview(); PreviewChanged = null;
        snapshot = null; settingsVisualOptions = null; preview = null;
        flyoutTitle = flyoutState = flyoutNote = null;
    }
}
