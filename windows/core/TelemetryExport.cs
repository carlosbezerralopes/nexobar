using System.Globalization;
using System.Text;
using System.Text.Json;

namespace NexoBar.Core;

// Opt-in export of the current physical reading only: the `atual.json` (v 1, rev 2) that the Mac widget reads.
// No history, no AI quotas, no conversation content (docs/SERVICO-TELEMETRIA.md, fixtures/telemetria/atual-rev2-windows.json).
public static class TelemetryExport
{
    public const int CadenceSeconds = 5, MaxBytes = 64 * 1024;
    // Sensor readings older than this are not exported as current (the app already shows them as unavailable).
    public static readonly TimeSpan MaxAge = TimeSpan.FromSeconds(15);
    public static string DefaultPath(string userProfile) => Path.Combine(userProfile, ".local", "state", "telemetria", "atual.json");

    // One line of UTF-8 JSON ending in LF. Missing data is null or absent, never zero; non-finite numbers become null.
    public static string Build(IEnumerable<Reading> readings, string host, DateTimeOffset now, double? uptimeSeconds, string producer)
    {
        var fresh = readings.Where(r => r.Unavailable is null && (now - r.CapturedAt).Duration() <= MaxAge).ToArray();
        var cpu = fresh.FirstOrDefault(r => r.Id == "cpu");
        var memory = fresh.FirstOrDefault(r => r.Id == "memory");
        // Stable order whatever the enumeration order of the caller: disks by disk number, GPUs by backend id.
        var disks = fresh.Where(r => r.Id.StartsWith("disk:", StringComparison.Ordinal))
            .OrderBy(r => int.TryParse(r.Id.AsSpan(5), NumberStyles.None, CultureInfo.InvariantCulture, out int n) ? n : int.MaxValue).ThenBy(r => r.Id, StringComparer.Ordinal).ToArray();
        var gpus = fresh.Where(r => r.Id.StartsWith("gpu:", StringComparison.Ordinal)).OrderBy(r => r.Id, StringComparer.Ordinal).ToArray();
        // The first GPU of the contract is the dedicated one when there is one; ids follow the enumeration order.
        var mainGpu = gpus.FirstOrDefault(g => !g.Id.Contains("integrated", StringComparison.OrdinalIgnoreCase)) ?? gpus.FirstOrDefault();
        using var stream = new MemoryStream();
        using (var w = new Utf8JsonWriter(stream))
        {
            w.WriteStartObject();
            w.WriteNumber("v", 1); w.WriteNumber("rev", 2);
            w.WriteString("host", host);
            w.WriteNumber("ts", now.ToUnixTimeSeconds());
            w.WriteString("hora", now.ToString("yyyy-MM-dd'T'HH:mm:sszzz", CultureInfo.InvariantCulture));
            w.WriteString("produtor", producer);
            w.WriteNumber("cadencia_s", CadenceSeconds);
            if (cpu is not null)
            {
                w.WriteStartObject("cpu");
                Num(w, "uso", cpu.Percent); Num(w, "temp", cpu.Temperature); w.WriteNull("load1");
                w.WriteEndObject();
            }
            if (memory is not null)
            {
                w.WriteStartObject("ram");
                Num(w, "usada_gb", Gb(memory.UsedBytes)); Num(w, "total_gb", Gb(memory.TotalBytes)); Num(w, "instalada_gb", Gb(memory.TotalBytes)); w.WriteNull("swap_gb");
                w.WriteEndObject();
            }
            if (disks.Length > 0) { w.WritePropertyName("ssd"); Disk(w, disks[0], withId: false); }
            if (mainGpu is not null) { w.WritePropertyName("gpu"); Gpu(w, mainGpu, 0, withId: false); }
            if (gpus.Length > 0)
            {
                w.WriteStartArray("gpus");
                for (int i = 0; i < gpus.Length; i++) Gpu(w, gpus[i], i, withId: true);
                w.WriteEndArray();
            }
            if (disks.Length > 0)
            {
                w.WriteStartArray("discos");
                foreach (var disk in disks) Disk(w, disk, withId: true);
                w.WriteEndArray();
            }
            Num(w, "uptime_s", uptimeSeconds is { } up ? Math.Floor(up) : null);
            w.WriteEndObject();
        }
        string json = Encoding.UTF8.GetString(stream.ToArray()) + "\n";
        if (Encoding.UTF8.GetByteCount(json) > MaxBytes) throw new InvalidOperationException("atual.json acima de 64 KiB");
        return json;
    }

    // Temp file in the same folder, then atomic replacement; the next tick retries when the target is locked.
    // Never replaces a file another producer wrote (the NexoBar service writes the same path).
    public static bool Write(string path, string json)
    {
        string temporary = path + ".new";
        try
        {
            if (File.Exists(path) && !IsOwn(path)) return false;
            Directory.CreateDirectory(Path.GetDirectoryName(Path.GetFullPath(path))!);
            File.WriteAllText(temporary, json, new UTF8Encoding(false));
            File.Move(temporary, path, true);
            return true;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            try { File.Delete(temporary); } catch (Exception) { }
            return false;
        }
    }

    // Deletes the file only when this exporter wrote it (produtor nexobar-windows/...): a stale file would look live to the Mac.
    public static bool RemoveOwn(string path)
    {
        try
        {
            if (!IsOwn(path)) return false;
            File.Delete(path);
            return true;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return false; }
    }

    static bool IsOwn(string path)
    {
        try
        {
            if (!File.Exists(path) || new FileInfo(path).Length > MaxBytes) return false;
            using var doc = JsonDocument.Parse(File.ReadAllText(path));
            return doc.RootElement.ValueKind == JsonValueKind.Object && doc.RootElement.TryGetProperty("produtor", out var producer) &&
                producer.ValueKind == JsonValueKind.String && producer.GetString() is { } text && text.StartsWith("nexobar-windows/", StringComparison.Ordinal);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException) { return false; }
    }

    static double? Gb(ulong? bytes) => bytes is { } b ? b / 1073741824d : null;
    static double? Mb(ulong? bytes) => bytes is { } b ? b / 1048576d : null;
    static void Num(Utf8JsonWriter w, string name, double? value)
    {
        if (value is { } v && double.IsFinite(v)) w.WriteNumber(name, Math.Round(v, 1)); else w.WriteNull(name);
    }
    static void Disk(Utf8JsonWriter w, Reading disk, bool withId)
    {
        w.WriteStartObject();
        if (withId) { w.WriteString("id", disk.Id); w.WriteString("nome", disk.Name); }
        Num(w, "ativo", disk.Percent); Num(w, "leitura_bs", disk.ReadRate is { } r ? Math.Round(r) : null); Num(w, "escrita_bs", disk.WriteRate is { } e ? Math.Round(e) : null);
        Num(w, "livre_gb", disk.TotalBytes is { } total && disk.UsedBytes is { } used && total >= used ? Gb(total - used) : null);
        if (!withId) Num(w, "temp", disk.Temperature);
        w.WriteEndObject();
    }
    static void Gpu(Utf8JsonWriter w, Reading gpu, int index, bool withId)
    {
        w.WriteStartObject();
        if (withId) { w.WriteString("id", "gpu:" + index.ToString(CultureInfo.InvariantCulture)); w.WriteString("nome", gpu.Name); }
        Num(w, "uso", gpu.Percent); Num(w, "temp", gpu.Temperature); Num(w, "vram_mb", Mb(gpu.UsedBytes)); Num(w, "vram_total_mb", Mb(gpu.TotalBytes));
        w.WriteEndObject();
    }
}
