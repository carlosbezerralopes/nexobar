using System.Text.Json;

namespace NexoBar.Core;

public enum AppCommandParseKind { None, Command, Invalid }
public sealed record AppCommandParse(AppCommandParseKind Kind, AppCommand? Command = null, string? Error = null);

/// <summary>
/// A request sent to the running app: open Customize (optionally on a page, slot or indicator) or show an indicator's detail.
/// For <see cref="Detail"/>, <see cref="Indicator"/> carries the id (URI query key "id"). Args, URI and JSON share one validator.
/// </summary>
public sealed record AppCommand(string Action, string? Page = null, string? Slot = null, string? Indicator = null)
{
    public const string Settings = "settings";
    public const string Detail = "detail";
    public const int MaximumUriLength = 2048;
    public static IReadOnlyList<string> Pages { get; } = ["overview", "widgets", "indicators", "stripTray", "format", "accounts", "service", "about"];

    private static readonly string[] ValuedForeignFlags = ["--data-directory", "--output", "--claude-id", "--export-telemetry"];

    public static bool IsUriArgument(string? arg) => arg is not null && arg.StartsWith("nexobar:", StringComparison.OrdinalIgnoreCase);

    /// <summary>True when a nexobar: argument shares the command line with anything else. A link only navigates: it never carries flags.</summary>
    public static bool MixesUriWithOtherArguments(IReadOnlyList<string> args) => args.Count != 1 && args.Any(IsUriArgument);

    public static bool ValidIndicator(string? id) => id is { Length: >= 1 and <= 256 } && !char.IsWhiteSpace(id[0]) && !char.IsWhiteSpace(id[^1]) && !id.Any(char.IsControl);

    /// <summary>The single validator: returns the canonical command (slot implies the widgets page) or null.</summary>
    private static AppCommand? Normalize(string? action, string? page, string? slot, string? indicator)
    {
        if (action == Detail) return page is null && slot is null && ValidIndicator(indicator) ? new AppCommand(Detail, null, null, indicator) : null;
        if (action != Settings) return null;
        if (page is not null && !Pages.Contains(page)) return null;
        if (slot is not null)
        {
            if (slot is not ("1" or "2" or "3")) return null;
            page ??= "widgets";
            if (page != "widgets") return null;
        }
        if (indicator is not null && !ValidIndicator(indicator)) return null;
        return new AppCommand(Settings, page, slot, indicator);
    }

    public static AppCommandParse FromArgs(IReadOnlyList<string> args)
    {
        string? uri = null, page = null, slot = null, indicator = null, detail = null;
        bool settings = false, hasPage = false, hasSlot = false, hasIndicator = false;
        AppCommandParse Bad(string error) => new(AppCommandParseKind.Invalid, null, error);
        if (MixesUriWithOtherArguments(args)) return Bad("O endereço nexobar: deve ser o único argumento.");
        for (int i = 0; i < args.Count; i++)
        {
            string arg = args[i];
            if (arg is null) return Bad("Argumento inválido.");
            if (IsUriArgument(arg))
            {
                if (uri is not null) return Bad("Mais de um endereço nexobar:.");
                if (arg.Length > MaximumUriLength) return Bad("Endereço nexobar: longo demais.");
                uri = arg;
                continue;
            }
            if (ValuedForeignFlags.Contains(arg, StringComparer.Ordinal)) { i++; continue; }
            bool NextValue(string name, out string value)
            {
                value = "";
                if (i + 1 >= args.Count || args[i + 1] is not { } next || next.StartsWith("--", StringComparison.Ordinal)) return false;
                value = next; i++;
                return true;
            }
            switch (arg)
            {
                case "--settings":
                    if (settings) return Bad("--settings repetido.");
                    settings = true; break;
                case "--page":
                    if (hasPage) return Bad("--page repetido.");
                    if (!NextValue(arg, out string p)) return Bad("--page exige um valor.");
                    hasPage = true; page = p; break;
                case "--slot":
                    if (hasSlot) return Bad("--slot repetido.");
                    if (!NextValue(arg, out string s)) return Bad("--slot exige um valor.");
                    hasSlot = true; slot = s; break;
                case "--indicator":
                    if (hasIndicator) return Bad("--indicator repetido.");
                    if (!NextValue(arg, out string n)) return Bad("--indicator exige um valor.");
                    hasIndicator = true; indicator = n; break;
                case "--detail":
                    if (detail is not null) return Bad("--detail repetido.");
                    if (!NextValue(arg, out string d)) return Bad("--detail exige um id.");
                    detail = d; break;
            }
        }
        bool any = settings || hasPage || hasSlot || hasIndicator || detail is not null;
        if (uri is not null)
        {
            if (any) return Bad("O endereço nexobar: não combina com outras opções.");
            return FromUri(uri) is { } fromUri ? new(AppCommandParseKind.Command, fromUri) : Bad("Endereço nexobar: inválido.");
        }
        if (!any) return new(AppCommandParseKind.None);
        if (detail is not null)
        {
            if (settings || hasPage || hasSlot || hasIndicator) return Bad("--detail não combina com --settings.");
            return Normalize(Detail, null, null, detail) is { } det ? new(AppCommandParseKind.Command, det) : Bad("Id de indicador inválido.");
        }
        if (hasSlot && hasPage && page != "widgets") return Bad("--slot só vale na página widgets.");
        return Normalize(Settings, page, slot, indicator) is { } cmd ? new(AppCommandParseKind.Command, cmd) : Bad("Página, slot ou indicador inválido.");
    }

    public static AppCommand? FromUri(string uri)
    {
        const string prefix = "nexobar://";
        if (uri is null || uri.Length > MaximumUriLength || !uri.StartsWith(prefix, StringComparison.OrdinalIgnoreCase) || uri.Contains('#')) return null;
        string rest = uri[prefix.Length..], query = "";
        int q = rest.IndexOf('?');
        if (q >= 0) { query = rest[(q + 1)..]; rest = rest[..q]; }
        if (rest.EndsWith('/')) rest = rest[..^1];
        string action = rest.ToLowerInvariant();
        string[] allowed = action switch { Settings => ["page", "slot", "indicator"], Detail => ["id"], _ => [] };
        if (allowed.Length == 0) return null;
        var values = new Dictionary<string, string>(StringComparer.Ordinal);
        if (query.Length > 0)
            foreach (string pair in query.Split('&'))
            {
                int eq = pair.IndexOf('=');
                if (eq <= 0) return null;
                string key = Uri.UnescapeDataString(pair[..eq]);
                if (!allowed.Contains(key) || !values.TryAdd(key, Uri.UnescapeDataString(pair[(eq + 1)..]))) return null;
            }
        return action == Detail
            ? Normalize(Detail, null, null, values.GetValueOrDefault("id"))
            : Normalize(Settings, values.GetValueOrDefault("page"), values.GetValueOrDefault("slot"), values.GetValueOrDefault("indicator"));
    }

    public string ToUri()
    {
        if (Action == Detail) return "nexobar://detail?id=" + Uri.EscapeDataString(Indicator ?? "");
        var parts = new List<string>();
        if (Page is not null) parts.Add("page=" + Uri.EscapeDataString(Page));
        if (Slot is not null) parts.Add("slot=" + Uri.EscapeDataString(Slot));
        if (Indicator is not null) parts.Add("indicator=" + Uri.EscapeDataString(Indicator));
        return "nexobar://settings" + (parts.Count == 0 ? "" : "?" + string.Join('&', parts));
    }

    public byte[] ToJson()
    {
        using var stream = new MemoryStream();
        using (var writer = new Utf8JsonWriter(stream))
        {
            writer.WriteStartObject();
            writer.WriteNumber("v", 1);
            writer.WriteString("action", Action);
            if (Page is not null) writer.WriteString("page", Page);
            if (Slot is not null) writer.WriteString("slot", Slot);
            if (Indicator is not null) writer.WriteString("indicator", Indicator);
            writer.WriteEndObject();
        }
        return stream.ToArray();
    }

    public static AppCommand? FromJson(ReadOnlySpan<byte> json)
    {
        try
        {
            var reader = new Utf8JsonReader(json, new JsonReaderOptions { MaxDepth = 4 });
            using var doc = JsonDocument.ParseValue(ref reader);
            if (reader.Read() || doc.RootElement.ValueKind != JsonValueKind.Object) return null;
            var seen = new HashSet<string>(StringComparer.Ordinal);
            string? action = null, page = null, slot = null, indicator = null;
            bool version = false;
            foreach (var property in doc.RootElement.EnumerateObject())
            {
                if (!seen.Add(property.Name)) return null;
                if (property.Name == "v")
                {
                    if (property.Value.ValueKind != JsonValueKind.Number || !property.Value.TryGetInt32(out int v) || v != 1) return null;
                    version = true;
                    continue;
                }
                if (property.Value.ValueKind != JsonValueKind.String) return null;
                string text = property.Value.GetString()!;
                switch (property.Name)
                {
                    case "action": action = text; break;
                    case "page": page = text; break;
                    case "slot": slot = text; break;
                    case "indicator": indicator = text; break;
                    default: return null;
                }
            }
            return version ? Normalize(action, page, slot, indicator) : null;
        }
        catch (Exception e) when (e is JsonException or InvalidOperationException or ArgumentException) { return null; }
    }
}
