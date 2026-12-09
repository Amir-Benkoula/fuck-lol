// Serialization interop: fixtures written here are read by the Rust tests, and the reverse.
// The same messages are defined in rust/tests/codec.rs: keep both in step.

using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.CompilerServices;
using Google.Protobuf;
using NetSpike.Proto;
using Xunit;

namespace NetSpike.Tests
{
    public class CodecTests
    {
        const uint ProtocolId = 0xC0FFEE01;
        const ulong Cookie = 0xFEDCBA9876543210;
        const ulong Nonce = 0x0123456789ABCDEF;

        static string FixturePath(string lang, string name, [CallerFilePath] string here = "")
            => Path.Combine(Path.GetDirectoryName(here), "..", "..", "fixtures", lang, name);

        // ---- Messages (one function per shape) ----

        static Point Pt(long x, long y) => new Point { XRaw = x, YRaw = y };

        static Command MoveToCmd(long x, long y) => new Command { MoveTo = new MoveTo { XRaw = x, YRaw = y } };

        static Command StopCmd() => new Command { Stop = new Stop() };

        static Hello MakeHello() => new Hello { ProtocolVersion = 1, PlayerName = "Zoë 勇者" };

        static Welcome MakeWelcome() => new Welcome { PlayerId = 255, TickRate = 30 };

        static Input InputEmpty() => new Input { ClientSeq = 1 };

        static Input InputCommands() => new Input
        {
            ClientSeq = uint.MaxValue,
            Commands = { MoveToCmd(long.MinValue, long.MaxValue), StopCmd(), MoveToCmd(0, 0), MoveToCmd(-1, 1L << 32) },
        };

        static Champion MakeChampion(long i, bool withTarget)
        {
            long x, y;
            if (i == 0) { x = long.MinValue; y = long.MaxValue; }
            else if (i == 9) { x = 0; y = 0; }
            else { x = (i - 5) << 32; y = -(i << 32) + i; }
            return new Champion
            {
                Id = (uint)(1000 + i),
                Owner = (uint)(28 * i),
                XRaw = x,
                YRaw = y,
                Target = withTarget ? Pt((i << 32) + 1, -i) : null,
            };
        }

        static Snapshot MakeSnapshot(ulong tick, int champions, bool withTarget)
        {
            var s = new Snapshot { Tick = tick };
            for (int i = 0; i < champions; i++) s.Champions.Add(MakeChampion(i, withTarget));
            return s;
        }

        static Ping MakePing() => new Ping { SentAt = ulong.MaxValue };

        static Pong MakePong() => new Pong { SentAt = 1 };

        // Deterministic filler so both languages write the same padding.
        static ByteString Filler(int n) => ByteString.CopyFrom(Enumerable.Range(0, n).Select(i => (byte)(i * 7 % 251)).ToArray());

        // Padding length that makes a datagram of `len` bytes without padding exactly 1,200 B:
        // 1 tag byte and a 2-byte length come with the field.
        static int PadLen(int len) => 1200 - len - 3;

        static ClientDatagram ClientFull() => new ClientDatagram
        {
            ProtocolId = ProtocolId,
            Cookie = Cookie,
            ClientNonce = Nonce,
            Hello = MakeHello(),
            Inputs = { InputCommands(), InputEmpty() },
            SnapshotAck = ulong.MaxValue,
            Ping = MakePing(),
            Disconnect = true,
            Padding = Filler(3),
        };

        static ServerDatagram ServerFull() => new ServerDatagram
        {
            ProtocolId = ProtocolId,
            Cookie = Cookie,
            Welcome = MakeWelcome(),
            InputAck = uint.MaxValue,
            Snapshot = MakeSnapshot(ulong.MaxValue, 10, true),
            Pong = MakePong(),
            Disconnect = true,
            ClientNonce = Nonce,
            Padding = Filler(3),
        };

        static ServerDatagram ChallengeReply() => new ServerDatagram { ProtocolId = ProtocolId, Cookie = Cookie, ClientNonce = Nonce };

        static ClientDatagram ClientHelloPadded()
        {
            var d = new ClientDatagram { ProtocolId = ProtocolId, ClientNonce = Nonce, Hello = MakeHello() };
            d.Padding = Filler(PadLen(d.CalculateSize()));
            return d;
        }

        static ServerDatagram ServerWelcomePadded()
        {
            var d = new ServerDatagram { ProtocolId = ProtocolId, Cookie = Cookie, Welcome = MakeWelcome() };
            d.Padding = Filler(PadLen(d.CalculateSize()));
            return d;
        }

        // ---- Fixture table ----

        static List<(string Name, IMessage Message)> Fixtures() => new List<(string, IMessage)>
        {
            ("hello.bin", MakeHello()),
            ("welcome.bin", MakeWelcome()),
            ("input_empty.bin", InputEmpty()),
            ("input_commands.bin", InputCommands()),
            ("snapshot_targets.bin", MakeSnapshot(ulong.MaxValue, 10, true)),
            ("snapshot_plain.bin", MakeSnapshot(1, 10, false)),
            ("snapshot_empty.bin", MakeSnapshot(1, 0, false)),
            ("ping.bin", MakePing()),
            ("pong.bin", MakePong()),
            ("client_full.bin", ClientFull()),
            ("server_full.bin", ServerFull()),
            ("challenge_reply.bin", ChallengeReply()),
            ("client_hello_padded.bin", ClientHelloPadded()),
            ("server_welcome_padded.bin", ServerWelcomePadded()),
        };

        // ---- Tests ----

        [Fact]
        public void WritesFixtures()
        {
            foreach (var (name, message) in Fixtures())
                File.WriteAllBytes(FixturePath("csharp", name), message.ToByteArray());
        }

        [Fact]
        public void DecodesRustFixtures()
        {
            foreach (var (name, expected) in Fixtures())
            {
                var bytes = File.ReadAllBytes(FixturePath("rust", name));
                var decoded = expected.Descriptor.Parser.ParseFrom(bytes);
                Assert.True(expected.Equals(decoded), $"{name}: values differ");
                // Step 4: identical bytes are noted, not required; they hold for this schema.
                Assert.True(bytes.SequenceEqual(expected.ToByteArray()), $"{name}: Rust and C# bytes differ");
                Assert.True(bytes.SequenceEqual(decoded.ToByteArray()), $"{name}: re-encoding changed the bytes");
            }
            Assert.Equal(23, ChallengeReply().CalculateSize());
            Assert.Equal(1200, ClientHelloPadded().CalculateSize());
            Assert.Equal(1200, ServerWelcomePadded().CalculateSize());
        }
    }
}
