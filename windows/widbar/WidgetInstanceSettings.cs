using System.Text.Json;
using System.Text.Json.Nodes;
using NexoBar.Core;

namespace NexoBar.Widget;

// Owned by one plugin instance. Unknown JSON fields survive edits by this version.
// Schema 2: slot ("auto" | "1" | "2" | "3"), widthOverride (null = inherit from the slot), showNames (null = inherit from the slot).
// Schema 1 is still read: widthOverride is kept, showNames=false stays false and showNames=true becomes "inherit".
internal sealed class WidgetInstanceSettings
{
    internal const string AutoSlot = "auto";
    private readonly JsonObject fields;
    internal string Slot { get; }
    internal int? WidthOverride { get; }
    internal bool? ShowNamesOverride { get; }
    private WidgetInstanceSettings(JsonObject fields, string? slot, int? width, bool? names)
    {
        this.fields = fields; Slot = NormalizeSlot(slot);
        WidthOverride = width is { } number ? Math.Clamp(number, WidgetLimits.MinWidth, WidgetLimits.MaxWidth) : null;
        ShowNamesOverride = names;
    }
    internal static string NormalizeSlot(string? slot) => slot is "1" or "2" or "3" ? slot : AutoSlot;
    internal static WidgetInstanceSettings Parse(string? json)
    {
        try
        {
            var fields = string.IsNullOrWhiteSpace(json) ? new() : JsonNode.Parse(json) as JsonObject ?? new();
            if (fields["schemaVersion"] is not JsonValue version || !version.TryGetValue<int>(out int schema) || schema is not (1 or 2))
                return new(fields, AutoSlot, null, null);
            int? width = fields["widthOverride"] is JsonValue widthValue && widthValue.TryGetValue<int>(out int number) ? number : null;
            bool? names = fields["showNames"] is JsonValue nameValue && nameValue.TryGetValue<bool>(out bool show) ? show : null;
            if (schema == 1) return new(fields, AutoSlot, width, names == false ? false : null);
            string? slot = fields["slot"] is JsonValue slotValue && slotValue.TryGetValue<string>(out string? text) ? text : null;
            return new(fields, slot, width, names);
        }
        catch (Exception error) when (error is JsonException or ArgumentException or InvalidOperationException)
        { return new(new(), AutoSlot, null, null); }
    }
    // Slot shown by this instance: its own choice, or the factory slot of its catalog item.
    internal string ResolvedSlot(WidgetGroup group) => WidgetGroups.ResolveSlot(group, Slot);
    internal int EffectiveWidth(int? inheritedWidth) => WidgetGroups.EffectiveWidth(WidthOverride, inheritedWidth ?? WidgetLimits.MaxWidth);
    // The instance's choice, else the slot's, else shown.
    internal bool ShowNamesFor(bool? slotValue) => ShowNamesOverride ?? slotValue ?? true;
    internal IReadOnlyList<string> PreviewQuotaLines(Reading reading, DateTimeOffset now,
        bool detailedCountdown, bool stackedQuotas, bool showQuotaReset)
        => Presentation.QuotaDisplayLines(reading, now, stackedQuotas, includeWindowLabels: false,
            showQuotaReset: showQuotaReset, detailedCountdown: detailedCountdown);
    // Compatibility for the renderer until it forwards all snapshot presentation flags.
    internal IReadOnlyList<string> PreviewQuotaValues(Reading reading, DateTimeOffset now, bool detailedCountdown)
        => PreviewQuotaLines(reading, now, detailedCountdown, stackedQuotas: true, showQuotaReset: true);
    internal WidgetInstanceSettings With(string? slot, int? width, bool? names) => new((JsonObject)fields.DeepClone(), slot, width, names);
    internal string ToJson()
    {
        var result = (JsonObject)fields.DeepClone();
        result["schemaVersion"] = 2; result["slot"] = Slot; result["widthOverride"] = WidthOverride; result["showNames"] = ShowNamesOverride;
        return result.ToJsonString();
    }
}

// Pure frame rules shared by the plugin and the options view (compiled by the bridge tests, no WinUI).
internal static class WidgetFrames
{
    internal static string SlotName(DisplaySnapshot? frame, string id) =>
        frame?.Slots?.FirstOrDefault(s => s.Id == id) is { } summary ? summary.Name : WidgetSlotOps.DefaultName(id);
    internal static string SlotLabel(DisplaySnapshot? frame, string id) => "Slot " + id + " · " + SlotName(frame, id);
    // A frame belongs to a slot only if it carries that slot id. A frame without id comes from an app that predates slots.
    internal static bool Accepts(DisplaySnapshot? frame, string slotId) => frame is not null && frame.WidgetOptions.SlotId == slotId;
    // App without slots: the group's own items on the first page, no rotation, width of the widest row.
    internal static DisplaySnapshot? FromLegacy(DisplaySnapshot? legacy, WidgetGroup group)
    {
        if (legacy is null || legacy.WidgetOptions.SlotId is not null) return null;
        var filtered = WidgetGroups.Filter(legacy, group)!;
        return filtered with { WidgetOptions = filtered.WidgetOptions with { Rotate = false, Width = WidgetGroups.DefaultWidth(filtered, group) } };
    }
    internal static string? HighlightLabel(DisplaySnapshot? frame, DateTimeOffset now) =>
        frame is { WidgetEnabled: true, WidgetOptions: { SlotId: { } id, HighlightUntil: { } until } } && until > now ? SlotLabel(frame, id) : null;
    internal static string? EmptyText(DisplaySnapshot? frame) =>
        frame is { WidgetEnabled: true, WidgetOptions.SlotId: { } id } && frame.Indicators.Count == 0 ? "Slot " + id + " vazio · configure no NexoBar" : null;
}
