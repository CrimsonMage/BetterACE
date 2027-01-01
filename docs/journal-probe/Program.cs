// Synthetic, private Linux MariaDB fixture only. See README.md before running.
using System.Diagnostics;
using ACE.Common;
using ACE.Database;
using ACE.Database.Adapter;
using ACE.Entity.Enum.Properties;

if (!File.Exists("db.sock") || !File.Exists("data/ace_shard/biota.ibd"))
    throw new Exception("Expected a disposable local shard in the working directory");
var cfg = new MasterConfiguration();
cfg.MySql.Shard.Host = Path.GetFullPath("db.sock");
ConfigManager.Initialize(cfg);
var db = new ShardDatabase();
uint Id(int i) => (uint)(0x50000001 + i * 3);
var players = Enumerable.Range(0, 250).Select(i => BiotaConverter.ConvertToEntityBiota(db.GetBiota(Id(i)))).ToArray();
var items = Enumerable.Range(0, 250).Select(i => BiotaConverter.ConvertToEntityBiota(db.GetBiota(Id(i) + 2))).ToArray();
var locks = Enumerable.Range(0, 500).Select(_ => new ReaderWriterLockSlim()).ToArray();
var saves = new List<(ACE.Entity.Models.Biota, ReaderWriterLockSlim)>();
var reads = new List<double>();
var service = new List<double>();
var latency = new List<double>();
void Read(int i)
{
    var start = Stopwatch.GetTimestamp();
    var p = db.GetBiota(Id(i));
    var inv = db.GetPossessedBiotasInParallel(Id(i));
    reads.Add(Stopwatch.GetElapsedTime(start).TotalMicroseconds);
    if (p.BiotaPropertiesString.Single().Value.Length != 3900 ||
        inv.Inventory.Count != 2 || inv.WieldedItems.Count != 0 ||
        inv.Inventory.Single(x => x.Id == Id(i) + 2).BiotaPropertiesIID.Single().Value != Id(i) + 1)
        throw new Exception("unexpected load");
}
for (int i = 0; i < 16; i++) Read(i);
if (!db.SaveBiota(players[0], locks[0])) throw new Exception("warmup");
double P(List<double> data, int p) => Math.Round(data.Order().ElementAt((data.Count * p + 99) / 100 - 1));
for (int run = 0; run < 5; run++)
{
    reads.Clear();
    service.Clear();
    latency.Clear();
    var begin = Stopwatch.GetTimestamp();
    for (int wave = 0; wave < 8; wave++)
    {
        var queued = Stopwatch.GetTimestamp();
        for (int group = 0; group < 250; group += 16)
        {
            var start = Stopwatch.GetTimestamp();
            saves.Clear();
            int end = Math.Min(group + 16, 250);
            for (int i = group; i < end; i++)
            {
                players[i].PropertiesString[PropertyString.Name] = new string((char)('b' + wave), 3900);
                saves.Add((players[i], locks[i]));
                if (i % 4 == 0)
                {
                    items[i].PropertiesString[PropertyString.Name] = new string((char)('b' + wave), 12);
                    saves.Add((items[i], locks[i + 250]));
                }
            }
            if (!db.SaveBiotasInParallel(saves)) throw new Exception("save");
            var done = Stopwatch.GetTimestamp();
            for (int i = group; i < end; i++)
            {
                service.Add(Stopwatch.GetElapsedTime(start, done).TotalMicroseconds);
                latency.Add(Stopwatch.GetElapsedTime(queued, done).TotalMicroseconds);
            }
            Read(group);
        }
    }
    var rate = 2000 / Stopwatch.GetElapsedTime(begin).TotalSeconds;
    var mixed = P(reads, 99);
    reads.Clear();
    for (int i = 0; i < 250; i++) Read(i * 73 % 250);
    for (int i = 0; i < 250; i++)
    {
        if (db.GetBiota(Id(i)).BiotaPropertiesString.Single().Value != new string('i', 3900)
            || (i % 4 == 0 && db.GetBiota(Id(i) + 2).BiotaPropertiesString.Single().Value != new string('i', 12)))
            throw new Exception("durable value mismatch");
    }
    Console.WriteLine($"metrics run={run} backend=ace rate={rate:F2} service99_us={P(service, 99)} p99_us={P(latency, 99)} mixed99_us={mixed} read50_us={P(reads, 50)} read95_us={P(reads, 95)} read99_us={P(reads, 99)}");
}
