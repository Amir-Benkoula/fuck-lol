// Runs the spike client at 30 Hz until its inputs are acked, the session ends or Ctrl-C.
// Thin host around NetSpike.Client, like rust/src/bin/client.rs.
// Flags: --server ip:port (127.0.0.1:7777), --inputs n (300), --silent-after seconds (test mode).

using System;
using System.Diagnostics;
using System.Globalization;
using System.Net;
using System.Threading;
using NetSpike;

static class Program
{
    const int TickRate = 30;

    static int Main(string[] args)
    {
        CultureInfo.CurrentCulture = CultureInfo.InvariantCulture; // dots in the printed numbers, whatever the machine locale
        var server = new IPEndPoint(IPAddress.Loopback, 7777);
        uint wanted = 300;
        double? silentAfter = null;
        for (int i = 0; i < args.Length; i += 2)
        {
            string value = i + 1 < args.Length ? args[i + 1] : "";
            switch (args[i])
            {
                case "--server": server = IPEndPoint.Parse(value); break;
                case "--inputs": wanted = uint.Parse(value, CultureInfo.InvariantCulture); break;
                case "--silent-after": silentAfter = double.Parse(value, CultureInfo.InvariantCulture); break;
                default:
                    Console.Error.WriteLine("usage: client [--server ip:port] [--inputs n] [--silent-after seconds]");
                    return 2;
            }
        }
        using var client = new Client(server, wanted);
        var session = client.Session;
        var r = session.Report;
        Console.WriteLine($"client on {client.LocalEndPoint}");

        bool stop = false;
        Console.CancelKeyPress += (_, e) => { e.Cancel = true; stop = true; };

        var clock = Stopwatch.StartNew();
        long period = Stopwatch.Frequency / TickRate;
        long n = 0;
        // Time and counters at the first applied snapshot: sent bytes, received bytes, sent and read datagrams.
        bool playing = false;
        TimeSpan playStart = TimeSpan.Zero;
        ulong sent0 = 0, recv0 = 0, dsent0 = 0, dread0 = 0;
        // Allocations per tick, measured around Tick only, from the first applied snapshot.
        long allocated = 0, allocTicks = 0;
        ulong lastTick = 0;
        bool tickDecreased = false;
        TimeSpan? welcomeAt = null;
        bool silent = false;
        TimeSpan lastSend = TimeSpan.Zero;
        ulong sentBefore;
        while (!stop && !session.IsDisconnected && (silentAfter != null || r.HighestInputAck < wanted))
        {
            TimeSpan now = clock.Elapsed;
            if (welcomeAt == null && session.State == ClientState.Connected) welcomeAt = now;
            if (silentAfter != null && welcomeAt != null && (now - welcomeAt.Value).TotalSeconds >= silentAfter.Value) silent = true;
            sentBefore = r.DatagramsSent;
            long a0 = GC.GetAllocatedBytesForCurrentThread();
            client.Tick(now, silent);
            long a1 = GC.GetAllocatedBytesForCurrentThread();
            if (r.DatagramsSent > sentBefore) lastSend = now;
            if (playing) { allocated += a1 - a0; allocTicks++; }
            if (r.LastAppliedTick < lastTick) tickDecreased = true;
            lastTick = r.LastAppliedTick;
            if (!playing && r.SnapshotsApplied > 0)
            {
                playing = true;
                playStart = clock.Elapsed;
                sent0 = r.BytesSent; recv0 = r.BytesReceived; dsent0 = r.DatagramsSent; dread0 = r.DatagramsRead;
            }
            n++;
            long wait = period * n - clock.ElapsedTicks;
            if (wait > 0) Thread.Sleep((int)Math.Ceiling(wait * 1000.0 / Stopwatch.Frequency));
        }
        TimeSpan end = clock.Elapsed;
        double secs = end.TotalSeconds;
        string endState = session.IsDisconnected ? $"Disconnected({session.Reason})" : session.State.ToString();
        bool timedOut = session.Reason == DisconnectReason.Timeout;
        client.Close();

        if (r.ConnectTime is TimeSpan ct) Console.WriteLine($"connect time: {ct.TotalMilliseconds:F1} ms");
        else Console.WriteLine("connect time: never connected");
        Console.WriteLine($"end state: {endState}");
        Console.WriteLine($"bytes per second: sent {r.BytesSent / secs:F0}, received {r.BytesReceived / secs:F0} (UDP payload)");
        if (playing)
        {
            double play = (end - playStart).TotalSeconds;
            Console.WriteLine($"connect phase: {sent0} B in {dsent0} datagrams sent, {recv0} B in {dread0} datagrams received");
            // 28 B of IPv4 and UDP headers per datagram.
            Console.WriteLine($"steady state ({play:F1} s from the first applied snapshot), bytes per second:");
            Console.WriteLine($"  up: payload {(r.BytesSent - sent0) / play:F0}, with headers {(r.BytesSent - sent0 + 28 * (r.DatagramsSent - dsent0)) / play:F0}");
            Console.WriteLine($"  down: payload {(r.BytesReceived - recv0) / play:F0}, with headers {(r.BytesReceived - recv0 + 28 * (r.DatagramsRead - dread0)) / play:F0}");
        }
        Console.WriteLine($"last applied tick ever decreased: {(tickDecreased ? "yes" : "no")}");
        if (allocTicks > 0) Console.WriteLine($"allocated bytes per tick (steady state, {allocTicks} ticks): {allocated / (double)allocTicks:F0}");
        if (silentAfter != null)
        {
            // Own clock, since start; the epoch times let the server's log be compared.
            double epoch0 = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds() / 1000.0 - secs;
            Console.WriteLine($"silent: last send at {lastSend.TotalSeconds:F3} s (epoch {epoch0 + lastSend.TotalSeconds:F3})");
            Console.WriteLine($"silent: last datagram read at {session.LastRx.TotalSeconds:F3} s (epoch {epoch0 + session.LastRx.TotalSeconds:F3})");
            Console.WriteLine($"silent: timeout at {secs:F3} s (epoch {epoch0 + secs:F3}), {(end - session.LastRx).TotalSeconds:F3} s after the last datagram read");
        }
        Console.WriteLine($"SUMMARY role=client inputs_sent={r.InputsSent} snapshots_received={r.SnapshotsReceived} snapshots_applied={r.SnapshotsApplied} stale_dropped={r.StaleDropped} rtt_ms_avg={r.RttMsAvg}");
        if (silentAfter != null) return timedOut ? 0 : 1;
        return r.HighestInputAck < wanted ? 1 : 0;
    }
}
