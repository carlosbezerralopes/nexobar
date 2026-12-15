using System.Buffers.Binary;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using Microsoft.Win32.SafeHandles;

namespace NexoBar.Core;

/// <summary>
/// Command pipe of the running app. One frame per connection: int32 little-endian size + UTF-8 JSON, both ways.
/// The request is an <see cref="AppCommand"/> JSON; the response is {"v":1,"ok":bool[,"ignored":true]}.
/// </summary>
public static class AppCommandChannel
{
    public const int MaximumFrameBytes = 4096;
    private static readonly int SessionId = System.Diagnostics.Process.GetCurrentProcess().SessionId;

    /// <summary>One key per data directory: absolute, without a trailing separator, case-folded. The mutex and the pipe both use it.</summary>
    public static string IsolationKey(string directory) => Path.GetFullPath(directory).TrimEnd('\\', '/').ToLowerInvariant();

    // The name carries the logon session: the app mutex is per session, so each session (console, RDP) has its own app and channel.
    public static string PipeName(string? isolationKey = null)
    {
        string identity = Environment.UserDomainName + "\\" + Environment.UserName + "\n" + (isolationKey ?? "default") + "\nsession" + SessionId + "\ncommand";
        return "NexoBar.Command.v1." + Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(identity)))[..24];
    }
}

public sealed class AppCommandServer : IDisposable
{
    private static readonly TimeSpan Debounce = TimeSpan.FromMilliseconds(250);
    private static readonly byte[] Accepted = Encoding.UTF8.GetBytes("""{"v":1,"ok":true}""");
    private static readonly byte[] Ignored = Encoding.UTF8.GetBytes("""{"v":1,"ok":true,"ignored":true}""");
    private static readonly byte[] Refused = Encoding.UTF8.GetBytes("""{"v":1,"ok":false}""");
    private readonly CancellationTokenSource lifetime = new();
    private readonly Task worker;
    private readonly Func<DateTimeOffset> clock;
    private DateTimeOffset? lastAccepted;
    private int disposed;

    /// <summary>onCommand runs on a background thread, before the response; keep it short and marshal to the UI thread.</summary>
    public AppCommandServer(Action<AppCommand> onCommand, string? isolationKey = null, Func<DateTimeOffset>? clock = null)
    {
        ArgumentNullException.ThrowIfNull(onCommand);
        this.clock = clock ?? (() => DateTimeOffset.UtcNow);
        string name = AppCommandChannel.PipeName(isolationKey);
        worker = Task.Run(async () =>
        {
            while (!lifetime.IsCancellationRequested)
            {
                try
                {
                    using var pipe = new NamedPipeServerStream(name, PipeDirection.InOut, 1, PipeTransmissionMode.Byte,
                        PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly);
                    await pipe.WaitForConnectionAsync(lifetime.Token).ConfigureAwait(false);
                    using var timeout = CancellationTokenSource.CreateLinkedTokenSource(lifetime.Token);
                    timeout.CancelAfter(TimeSpan.FromSeconds(1));
                    await Serve(pipe, onCommand, timeout.Token).ConfigureAwait(false);
                }
                catch (OperationCanceledException) when (lifetime.IsCancellationRequested) { break; }
                catch (Exception)
                { try { await Task.Delay(250, lifetime.Token).ConfigureAwait(false); } catch (OperationCanceledException) { break; } }
            }
        });
    }

    private async Task Serve(NamedPipeServerStream pipe, Action<AppCommand> onCommand, CancellationToken token)
    {
        byte[] response = Refused;
        try
        {
            byte[] header = new byte[4];
            await pipe.ReadExactlyAsync(header, token).ConfigureAwait(false);
            int size = BinaryPrimitives.ReadInt32LittleEndian(header);
            if (size is > 0 and <= AppCommandChannel.MaximumFrameBytes)
            {
                byte[] data = new byte[size];
                await pipe.ReadExactlyAsync(data, token).ConfigureAwait(false);
                if (AppCommand.FromJson(data) is { } command)
                {
                    DateTimeOffset now = clock();
                    if (lastAccepted is { } last && now - last < Debounce && now >= last) response = Ignored;
                    else
                    {
                        lastAccepted = now;
                        try { onCommand(command); response = Accepted; } catch (Exception) { response = Refused; }
                    }
                }
            }
        }
        catch (Exception e) when (e is IOException or OperationCanceledException or EndOfStreamException) { if (lifetime.IsCancellationRequested) throw; return; }
        byte[] frame = new byte[4 + response.Length];
        BinaryPrimitives.WriteInt32LittleEndian(frame, response.Length);
        response.CopyTo(frame, 4);
        await pipe.WriteAsync(frame, token).ConfigureAwait(false);
        await pipe.FlushAsync(token).ConfigureAwait(false);
    }

    public void Dispose()
    {
        if (Interlocked.Exchange(ref disposed, 1) != 0) return;
        lifetime.Cancel();
        try { worker.GetAwaiter().GetResult(); } finally { lifetime.Dispose(); }
    }
}

public enum AppCommandSendResult { Delivered, Ignored, Rejected, NoServer, Failed }

public static class AppCommandClient
{
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetNamedPipeServerProcessId(SafePipeHandle pipe, out uint serverProcessId);

    /// <summary>
    /// Sends one command. No server within the connect timeout (default 1 s) gives NoServer; I/O errors and a cancelled
    /// <paramref name="cancellationToken"/> give Failed. onServerProcess gets the server PID after connecting, before writing.
    /// </summary>
    public static async Task<AppCommandSendResult> SendAsync(AppCommand command, string? isolationKey = null, TimeSpan? connectTimeout = null,
        Action<int>? onServerProcess = null, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(command);
        try
        {
            byte[] payload = command.ToJson();
            if (payload.Length > AppCommandChannel.MaximumFrameBytes) return AppCommandSendResult.Failed;
            using var pipe = new NamedPipeClientStream(".", AppCommandChannel.PipeName(isolationKey), PipeDirection.InOut,
                PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly);
            int timeoutMs = (int)Math.Clamp((connectTimeout ?? TimeSpan.FromSeconds(1)).TotalMilliseconds, 1, 60_000);
            try { await pipe.ConnectAsync(timeoutMs, cancellationToken).ConfigureAwait(false); }
            catch (TimeoutException) { return AppCommandSendResult.NoServer; }
            if (onServerProcess is not null && OperatingSystem.IsWindows() && GetNamedPipeServerProcessId(pipe.SafePipeHandle, out uint pid))
            { try { onServerProcess((int)pid); } catch (Exception) { } }
            using var io = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
            io.CancelAfter(TimeSpan.FromSeconds(2));
            byte[] frame = new byte[4 + payload.Length];
            BinaryPrimitives.WriteInt32LittleEndian(frame, payload.Length);
            payload.CopyTo(frame, 4);
            await pipe.WriteAsync(frame, io.Token).ConfigureAwait(false);
            await pipe.FlushAsync(io.Token).ConfigureAwait(false);
            byte[] header = new byte[4];
            await pipe.ReadExactlyAsync(header, io.Token).ConfigureAwait(false);
            int size = BinaryPrimitives.ReadInt32LittleEndian(header);
            if (size is <= 0 or > 256) return AppCommandSendResult.Failed;
            byte[] data = new byte[size];
            await pipe.ReadExactlyAsync(data, io.Token).ConfigureAwait(false);
            using var doc = JsonDocument.Parse(data);
            var root = doc.RootElement;
            if (root.ValueKind != JsonValueKind.Object || !root.TryGetProperty("v", out var v) || v.ValueKind != JsonValueKind.Number || !v.TryGetInt32(out int version) || version != 1 ||
                !root.TryGetProperty("ok", out var ok) || ok.ValueKind is not (JsonValueKind.True or JsonValueKind.False)) return AppCommandSendResult.Failed;
            if (ok.ValueKind == JsonValueKind.False) return AppCommandSendResult.Rejected;
            return root.TryGetProperty("ignored", out var ignored) && ignored.ValueKind == JsonValueKind.True ? AppCommandSendResult.Ignored : AppCommandSendResult.Delivered;
        }
        catch (Exception e) when (e is IOException or OperationCanceledException or JsonException or UnauthorizedAccessException or System.Net.Sockets.SocketException or InvalidOperationException)
        { return AppCommandSendResult.Failed; }
    }
}
