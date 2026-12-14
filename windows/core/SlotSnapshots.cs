namespace NexoBar.Core;

// The four immutable frames the app publishes each cycle: the legacy channel plus one per slot.
public sealed record SlotFrameSet(DisplaySnapshot Legacy, IReadOnlyList<DisplaySnapshot> Slots)
{
    public DisplaySnapshot For(string? slotId) => Slots.FirstOrDefault(s => s.WidgetOptions.SlotId == slotId) ?? Legacy;
}

// Pure frame builders. Call them on the UI thread (the slots are mutable); the bridge workers only read the finished frames.
public static class SlotSnapshots
{
    // Sanitized view of one reading for the bridge: no source path, no activity text, no failure detail.
    public static DisplayIndicator Indicator(IndicatorPreference preference, Reading reading, string label) =>
        new(preference.Id, label, reading with { Source = "", Activity = "Atividade não informada pela fonte",
            Unavailable = reading.Unavailable is null ? null : "Fonte indisponível" },
            preference.ShowTemperature, preference.ShowFreeSpace, preference.ShowRates);

    // indicators = every enabled indicator that is present, already sanitized (empty when nothing may leave the app).
    public static SlotFrameSet BuildAll(Preferences preferences, IReadOnlyList<DisplayIndicator> indicators, DateTimeOffset now) =>
        new(Legacy(preferences, indicators, now), WidgetSlotOps.Ids.Select(id => Build(preferences, indicators, id, now)).ToArray());

    // Old channel, for a companion that predates slots: the union of the enabled slots (hardware on row 0, agents on row 1), paged by 8 and
    // rotating when it does not fit one page, as that companion always did. It keeps Slot 1's slot id, so a slot-aware companion never uses it.
    public static DisplaySnapshot Legacy(Preferences preferences, IReadOnlyList<DisplayIndicator> indicators, DateTimeOffset now)
    {
        var frame = Build(preferences, indicators, "1", now);
        var options = preferences.Displays;
        var present = new Dictionary<string, DisplayIndicator>(StringComparer.Ordinal);
        foreach (var indicator in indicators) present.TryAdd(indicator.Id, indicator);
        var slots = options.WidgetSlots is { Count: > 0 } saved ? saved : WidgetSlotOps.Factory(present.Keys.ToArray());
        var on = slots.Where(s => s.Enabled).OrderBy(s => s.Id, StringComparer.Ordinal).ToArray();
        var ids = on.SelectMany(s => s.Items.OrderBy(x => x.Row).ThenBy(x => x.Order).Select(x => x.Id)).Where(present.ContainsKey).Distinct(StringComparer.Ordinal).ToArray();
        if (on.Length == 0 || ids.Length == 0) return frame;
        var hardware = ids.Where(i => !Preferences.IsProvider(i)).ToArray(); var agents = ids.Where(Preferences.IsProvider).ToArray();
        var placements = hardware.Select((id, order) => new WidgetPlacement(id, 0, order))
            .Concat(agents.Select((id, order) => new WidgetPlacement(id, hardware.Length > 0 ? 1 : 0, order))).ToArray();
        int width = on.Max(s => WidgetSlotOps.EffectiveWidth(s, s.Items.Select(x => x.Id).Where(present.ContainsKey).ToArray()));
        bool rotate = ids.Length > 8;
        var widget = frame.WidgetOptions with { ItemsPerPage = Math.Min(ids.Length, 8), Rotate = rotate, Width = width, Placements = placements, HighlightUntil = null };
        bool enabled = options.WidgetEnabled;
        return frame with { WidgetEnabled = enabled, WidgetOptions = widget,
            Indicators = Array.AsReadOnly(enabled ? hardware.Concat(agents).Select(id => present[id]).ToArray() : []) };
    }

    public static DisplaySnapshot Build(Preferences preferences, IReadOnlyList<DisplayIndicator> indicators, string slotId, DateTimeOffset now)
    {
        var options = preferences.Displays;
        var present = new Dictionary<string, DisplayIndicator>(StringComparer.Ordinal);
        foreach (var indicator in indicators) present.TryAdd(indicator.Id, indicator);
        // A profile that is not migrated yet shows the factory slots; it never becomes three empty ones.
        var slots = options.WidgetSlots is { Count: > 0 } saved ? saved : WidgetSlotOps.Factory(present.Keys.ToArray());
        var slot = WidgetSlotOps.Find(slots, slotId) ?? WidgetSlotOps.Find(slots, "1") ?? WidgetSlotOps.DefaultSlot("1");
        bool enabled = options.WidgetEnabled && slot.Enabled;
        // Slot order: row, then position; only items that are present. Rows are compacted so an empty row leaves no gap.
        var items = slot.Items.Where(x => present.ContainsKey(x.Id)).OrderBy(x => x.Row).ThenBy(x => x.Order).ToArray();
        var rows = items.Select(x => x.Row).Distinct().ToArray();
        var placements = items.GroupBy(x => x.Row).SelectMany(g => g.Select((x, order) => new WidgetPlacement(x.Id, Array.IndexOf(rows, g.Key), order))).ToArray();
        var shown = enabled ? items.Select(x => present[x.Id]).ToArray() : [];
        var widget = new DisplayWidgetOptions(Math.Clamp(Math.Max(items.Length, 1), 1, WidgetLimits.MaxItemsPerSlot), "customRows",
            Rotate: false, Width: WidgetSlotOps.EffectiveWidth(slot, items.Select(x => x.Id).ToArray()), Placements: placements,
            RowGap: slot.RowGap, Alignment: slot.Alignment, SlotId: slot.Id, SlotName: WidgetSlotOps.SafeName(slot.Name, slot.Id), ShowNames: slot.ShowNames,
            HighlightUntil: enabled && slot.HighlightUntil is { } until && until > now ? until : null);
        var summary = slots.Select(s => new DisplaySlotSummary(s.Id, WidgetSlotOps.SafeName(s.Name, s.Id), s.Enabled,
            s.Items.Count(x => present.ContainsKey(x.Id)))).ToArray();
        return new DisplaySnapshot(1, now, enabled, widget, Array.AsReadOnly(shown), preferences.MemoryNominal, preferences.StackedQuotas,
            preferences.DetailedCountdown, preferences.ShowQuotaReset, preferences.GpuMemory, summary);
    }
}
