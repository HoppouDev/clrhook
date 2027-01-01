// The program that the end-to-end tests attach to.
// It runs the scenario named on each line of its input, and prints "done" after each.

using System;
using System.Collections.Generic;
using System.Numerics;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;

namespace MyApp;

static class Program
{
    static void Main()
    {
        Console.WriteLine("done");
        while (Console.ReadLine() is { } scenario)
        {
            Run(scenario);
            Console.WriteLine("done");
        }
    }

    static void Run(string scenario)
    {
        switch (scenario)
        {
            case "version":
                Console.WriteLine(Environment.Version);
                break;
            case "numbers":
                Methods.Numbers(-1, 255, -2, 65535, -3, 4000000000, -4, ulong.MaxValue, -5, 6, 1.5f, -2.5, true, 'x', Color.Green, DayOfWeek.Friday);
                Methods.Numbers(sbyte.MinValue, 0, short.MinValue, 0, int.MinValue, 0, long.MinValue, 0, nint.MinValue, 0, -0.25f, 1e300, false, 'é', Color.Red, DayOfWeek.Sunday);
                break;
            case "overloads":
                Methods.Pick(1);
                Methods.Pick(2L);
                Methods.Pick('3');
                Methods.Pick("4");
                break;
            case "objects":
                Player ann = new("Ann"), bob = new("Bob");
                ann.Greet(ann);
                ann.Greet(bob);
                ann.Greet(null);
                ann.Follow(bob);
                ann.Follow(null);
                break;
            case "names":
                new Player("Cem").Rename("Dee");
                Player.Stats.Reset(5);
                new Box<string>("text").Open(1);
                new Box<int>(7).Open(2);
                break;
            case "built-in types":
                Console.WriteLine($"[{"ab".PadRight(4)}] {5.GetTypeCode()}");
                break;
            case "lambdas":
                Console.WriteLine(Closures.Capture(4, "four")());
                break;
            case "nested enums":
                Console.WriteLine($"{Shelf<int>.Label(Shelf<int>.Size.Large)} {Shelf<string>.Next(Shelf<string>.Size.Small)}");
                break;
            case "fields":
                Boss eve = new("Eve") { Health = 1e3, Rank = 'é' };
                Player flo = new("Flo") { Friend = eve, Last = new() { Source = eve, Amount = 5, Fatal = true } };
                eve.Show();
                flo.Show();
                Hit hit = new() { Amount = 6 };
                Methods.Hits(flo.Last, ref hit, new() { Same = 1.5f });
                flo.Last.Apply();
                Methods.Team([eve, null, flo]);
                break;
            case "inherited fields":
                new Numbers().Show();
                break;
            case "copied classes":
                Console.SetOut(Console.Out);
                Console.WriteLine("set");
                break;
            case "other boxes":
                Console.WriteLine(new Box<string>("text").Peek());
                try
                {
                    Console.WriteLine(new Box<int>(1).Peek());
                }
                catch (InvalidCastException)
                {
                    Console.WriteLine("no box of numbers");
                }
                break;
            case "classes":
                Boss gus = new("Gus");
                Rock rock = new();
                Methods.Meet(gus, gus, gus);
                Methods.Meet(rock, rock, "text");
                Methods.Meet(new Player("Hal") { Friend = rock }, rock, null);
                Methods.Meet(rock, gus, new int[] { 1 });
                Methods.Meet(rock, rock, 5);
                Console.WriteLine(Color.Red.CompareTo(Color.Green));
                break;
            case "null field":
                new Rock().Move(2);
                break;
            case "strings":
                Methods.Text("plain");
                Methods.Text("Grüße, 世界 😀");
                Methods.Text("");
                Methods.Text(null);
                break;
            case "arrays":
                Methods.Arrays([1, -2, 3], [true, false], [new(1, 2, 3), new(4, 5, 6)], ["one", null, "three"]);
                Methods.Arrays([], [], [], null);
                break;
            case "structs":
                Methods.Structs(new(1.5f, -2.5f, 3), new(1, 2, 3), new(4, new(5, 6, 7), true), new(8, 9, 10));
                Methods.Structs(default, new(255, 0, -1), new(long.MinValue, default, false), new(-1, -2, -3));
                break;
            case "references":
                int number = 1;
                Position position = new(1, 2, 3);
                string? text = "old";
                Color color = Color.Red;
                Methods.References(ref number, out double result, in position, ref text, ref color);
                Console.WriteLine($"{number} {result} {position} {text} {color}");
                position.Move(10);
                break;
            case "changes":
                Methods.Change(1, 2, 3, 4.5f, 5.5, false, 'g', Color.Red, new(1, 2, 3), new(4, new(5, 6, 7), false), 8);
                break;
            case "results":
                Console.WriteLine($"{Methods.Divide(-5)} {Methods.Divide(5)}");
                try
                {
                    Methods.Divide(0);
                }
                catch (DivideByZeroException)
                {
                    Console.WriteLine("no result");
                }
                Console.WriteLine($"{Methods.NameOf(new("Ida"))} {Methods.NameOf(null)}");
                Console.WriteLine($"{Methods.IsRed(Color.Red)} {Methods.IsRed(Color.Green)}");
                Console.WriteLine($"{Methods.Scale(new(1, 2, 3), 0.5f)} {Methods.Grow(4)}");
                Console.WriteLine($"{Methods.Strike(new("Jo"), 3)} {Methods.Strike(new("Kim"), 0)}");
                int[] numbers = [1, 2];
                Methods.First(numbers)++;
                Console.WriteLine(string.Join(' ', numbers));
                break;
            case "new results":
                foreach (int one in new[] { 3, 500 })
                {
                    Console.WriteLine($"{Methods.Shrink(one)} {Methods.Half(one)} {Methods.IsOdd(one)} {Methods.Paint(one)} {Methods.Place(one)}");
                }
                break;
            case "skipped results":
                Console.WriteLine($"{Methods.Shrink(7)} {Methods.Half(7)} {Methods.IsOdd(7)} {Methods.Paint(7)} {Methods.Place(7)} {Methods.Spare(7)}");
                break;
            case "other objects":
                Player ida = new("Ida"), jo = new("Jo"), kim = new("Kim") { Friend = ida };
                Console.WriteLine($"{Methods.Rival(ida, jo)} {Methods.Rival(kim, jo)}");
                Console.WriteLine($"{Methods.Nearest(ida, new())} {Methods.Longest([1], [2, 3]).Length} {Methods.Title(ida, "nobody")} {Methods.Title(ida, null) ?? "null"}");
                try
                {
                    Console.WriteLine(Methods.Clone(ida, "copy"));
                }
                catch (InvalidCastException)
                {
                    Console.WriteLine("no player");
                }
                break;
            case "new strings":
                Console.WriteLine($"'{Methods.Motto(0)}' {Methods.Motto(1).Replace('\0', '0')} {Methods.Motto(2).Length} {Methods.Motto(3)}");
                Console.WriteLine($"{Methods.Echo(5)} {Methods.Any(5)} '{Environment.OSVersion.ServicePack}' {Methods.Echoes()}");
                break;
            case "new objects":
                Console.WriteLine($"{Methods.Load("Ned", "text", 1)} {Methods.Newcomer()} {Methods.Loads()}");
                Console.WriteLine($"{Methods.Make(0)} {Methods.Make(1)} {Methods.Make(2)} {(Methods.Make(3) as List<int>)?.Capacity} {Methods.Make(4)}");
                Console.WriteLine($"{Methods.Failure("text")?.Message} {Methods.Failure(null)?.InnerException?.Message}");
                Console.WriteLine($"{Methods.Sizes(0)?.Length} {Methods.Sizes(3)?[2]} {string.Join(' ', Methods.Positions())}");
                try
                {
                    Methods.Make(5);
                }
                catch (ArgumentException error)
                {
                    Console.WriteLine(error.Message);
                }
                break;
            case "new structs":
                Player may = new("May");
                Console.WriteLine($"{News.Entry(3)} {News.Ship(may, 4)} {News.Wrap(5)}");
                Console.WriteLine(News.CountWrong(one => $"{News.Ship(may, one)}" == $"True <late 0  [] (, ) Red False 0 <>> 7 note {one} (1 2 3) [{one}] (entry {one}, {one}) May"));
                break;
            case "new arguments":
                Player amy = new("Amy");
                Console.WriteLine(News.Describe("text", amy, new() { Note = "old", Owner = amy }, [1, 2], 3, false, new Rock(), null));
                Console.WriteLine(News.Describe(null, amy, default, [], 4, true, new Rock(), 5));
                Console.WriteLine($"{News.Greet(amy, "Ben")}, {News.Greet(amy, "nobody")}");
                Console.WriteLine($"{News.Label(0) ?? "null"} {News.Label(1)} {News.Label(2)} {News.Pack(1)} {News.Send("sent", 1).Result}");
                foreach (object other in new object[] { new Player("Cat"), "text" })
                {
                    try
                    {
                        Console.WriteLine(News.Replace(amy, other));
                    }
                    catch (InvalidCastException)
                    {
                        Console.WriteLine("no player");
                    }
                }
                Console.WriteLine(News.CountWrong(one => News.Greet(amy, $"{one}") == $"Amy greets the great {one}"));
                Console.WriteLine(News.CountWrongTasks(async one => (await News.Send($"{one}", one))?.ToString() == $"new <{one}> {one + 1} 0  [] (, ) Red False 0 <>").Result);
                break;
            case "calls":
                Team team = new(new Player("Ann"), new Boss("Bob"));
                for (int tick = 1; tick < 7; tick++)
                {
                    try
                    {
                        Console.WriteLine(Calls.Tick(team, tick));
                    }
                    catch (ArgumentException error)
                    {
                        Console.WriteLine(error.Message);
                    }
                }
                Calls.Rest(1);
                Console.WriteLine(Calls.Leader(team));
                Console.WriteLine(News.CountWrong(one => Calls.Read(new(), one) == $"note {one}"));
                Console.WriteLine(Calls.Arrive(4).GetAwaiter().GetResult());
                Console.WriteLine($"{Calls.Title(new())} {Calls.IsOptional(new("any"))} {Calls.Grows(team)}");
                break;
            case "new arrays":
                Player nan = new("Ann"), pat = new("Bob");
                Console.WriteLine($"{News.Names(0)?.Length} {string.Join(' ', News.Names(3) ?? [])}, {News.Table(3).Length} {string.Join('|', News.Table(3).Select(row => string.Join(' ', row)))}, {string.Join('|', News.Triangle(3).Select(row => string.Join(' ', row)))}");
                Console.WriteLine($"{string.Join(' ', News.Flags())} {string.Join(' ', News.Scores("Cid"))} {string.Join<Player?>(' ', News.Crew(nan, pat))} {News.Crew(nan, null).Length}");
                Console.WriteLine($"{string.Join<Load?>(' ', News.Loads(2))} {News.Join(["a", "b"], nan)}");
                foreach (Action wrong in new Action[] { () => News.Loads(5), () => News.Entities(nan), () => News.Entities("text") })
                {
                    try
                    {
                        wrong();
                        Console.WriteLine("accepted");
                    }
                    catch (Exception error)
                    {
                        Console.WriteLine(error.GetType().Name);
                    }
                }
                Console.WriteLine(News.CountWrong(one => string.Join(' ', News.Names(one % 9) ?? ["none"]) == string.Join(' ', Enumerable.Range(0, one % 9).Select(name => $"name {name}"))));
                Console.WriteLine(News.CountWrong(one => string.Join(' ', News.Swap($"{one}", $"{one + 1}")) == $"{one + 1} {one}"));
                Console.WriteLine(News.CountWrong(one => string.Join(' ', News.Scores($"{one}")) == $"({one}, 1) (, 2) ({one}, 3)"));
                break;
            case "type parameters":
                Player pia = new("Kim") { Friend = new Player("Max") };
                Generics.Show(5);
                Generics.Show<int?>(6);
                Generics.Show<int?>(null);
                Generics.Show<object>(7);
                Generics.Show<sbyte>(-8);
                Generics.Show(true);
                Generics.Show("text");
                Generics.Show<string?>(null);
                Generics.Show<Entity>(pia);
                Generics.Show(new Boss("Lea"));
                Generics.Show(new Position(1, 2.5, 3));
                Generics.Show(new Hit { Amount = 4 });
                Generics.Show(Color.Red);
                Console.WriteLine($"{Generics.Same(1)} {Generics.Same<int?>(2)} {Generics.Same<object>(3)} {Generics.Same<long>(4)} {Generics.Same("5")}");
                Console.WriteLine($"{Generics.Pick("a", "b")} {Generics.Pick<object>(1, "b")} {Generics.Pick(1, 2)} {Generics.Pick<object?>(null, 3)}");
                Console.WriteLine($"{Generics.Any("a")} {Generics.Any((object)"b")}");
                Console.WriteLine($"{string.Join(' ', Generics.Row(1))} {Generics.Later(1).Result} {Generics.Later("b").Result} {new Box<int>(5).Take().Result}");
                Cell<Position> cell = new(new(1, 1, 1));
                cell.Set(new(2, 2, 2));
                Cell<Player?> players = new(null);
                players.Set(pia);
                Cell<string> texts = new("old");
                texts.Set("new");
                Console.WriteLine($"{cell.Get()} {players.Get()} {texts.Get()}");
                foreach (Func<object?> make in new Func<object?>[] { () => Generics.Text("a"), () => Generics.Text<object>(1), () => Generics.Text<IComparable>(1), () => Generics.Text(1), () => Generics.Text(pia) })
                {
                    try
                    {
                        Console.WriteLine(make());
                    }
                    catch (InvalidCastException)
                    {
                        Console.WriteLine("no text");
                    }
                }
                Console.WriteLine(News.CountWrong(one => Generics.Pick($"{one}", $"{one + 1}") == $"? {one + 1} true {one + 1}" && Generics.Same(one % 90 + 1) == (one % 90 + 1) * 10));
                break;
            case "failing delegates":
                Console.WriteLine(Delegates.Caught(() => Delegates.Apply(number => number + 1, -1)));
                Delegates.Failing()();
                Console.WriteLine("survived");
                break;
            case "delegates":
                Player roy = new("Roy");
                Console.WriteLine($"{Delegates.Apply(number => number + 1, 5)} {Delegates.Apply(number => number + 1, 6)}");
                Console.WriteLine($"{Delegates.Naming()("a", roy)} {Delegates.Naming()("b", null)} {Delegates.Caught(() => Delegates.Naming()(null, roy))}");
                Delegates.Moving()(new(1, 2, 3), true);
                string[] words = ["b", "ccc", "dd", ""];
                Array.Sort(words, Delegates.Order());
                Console.WriteLine(string.Join(' ', words));
                int changed = 7;
                Delegates.Changing()(ref changed, new(3, 2, 1));
                Console.WriteLine($"{changed} {Delegates.Best()(roy)} {Delegates.Best()(null)} {string.Join<Load?>(' ', Delegates.Loads()(2))}");
                Console.WriteLine(Delegates.Either(true));
                Console.WriteLine($"{Delegates.Register()} {Delegates.Table().Count}");
                Watcher<string> watcher = new("text");
                int raised = 0;
                watcher.Changed += number => raised += number;
                Console.WriteLine($"{watcher.Raise(3)} {raised}");
                Console.WriteLine(typeof(Program).Assembly.GetTypes().Length > 1 && typeof(object).Assembly.GetTypes().Length > 1);
                Console.WriteLine(News.CountWrong(one => Delegates.Apply(number => number + 1, one) == one * 2 && Delegates.Naming()($"{one}", roy) == $"{one} of Roy"));
                break;
            case "generic structs":
                Console.WriteLine($"{Methods.Half((int?)8)?.ToString() ?? "null"} {Methods.Half(null)?.ToString() ?? "null"} {Methods.Split(0)} {Methods.Split(3)} {Methods.Enter(("Ida", 5))}");
                break;
            case "structs with objects":
                Player lea = new("Lea");
                Console.WriteLine($"{Methods.Best("Ida", "Jo")} {Methods.Best("Ida", null)} {Methods.Swaps()}");
                Console.WriteLine($"{Methods.Aim(new() { Amount = 2 }, lea)} {Methods.Aim(new() { Source = lea }, null)}");
                Console.WriteLine($"{Methods.Own("Ida", lea)} {Methods.Own("Ida", null)}");
                Nest nest = Methods.Fill(lea, new int[] { 1, 2 });
                Console.WriteLine($"{nest.Hit} {nest.Numbers?.Length ?? 0}");
                foreach (Action wrong in new Action[] { () => Methods.Own("Ida", "Jo"), () => Methods.Fill(lea, "Jo") })
                {
                    try
                    {
                        wrong();
                        Console.WriteLine("accepted");
                    }
                    catch (InvalidCastException)
                    {
                        Console.WriteLine("refused");
                    }
                }
                break;
            case "nested types":
                Player moe = new("Moe");
                List<int> three = [1, 2, 3];
                Console.WriteLine($"{Methods.Pair(0)} {Methods.Pair(5)} {Methods.Spot()} {Methods.Deep(moe)}");
                (string[]? names, List<int>? list) = Methods.Lists(new string[] { "a" }, three);
                Console.WriteLine($"{names?.Length ?? 0} {list?.Count ?? 0} {Methods.Token(new CancellationTokenSource(0)).CanBeCanceled}");
                foreach (Action wrong in new Action[] { () => Methods.Lists(three, null), () => Methods.Lists(null, new List<long>()), () => Methods.Token(moe) })
                {
                    try
                    {
                        wrong();
                        Console.WriteLine("accepted");
                    }
                    catch (InvalidCastException)
                    {
                        Console.WriteLine("refused");
                    }
                }
                break;
            case "async":
                Console.WriteLine(Methods.Wait(4).Result);
                break;
            case "task values":
                Console.WriteLine($"{Methods.Fetch("text").Result} {Methods.Fetch(5).Result} {Methods.Relay().AsTask().Result} {Methods.Pack(1).Result}");
                Console.WriteLine($"{new Box<string>("").Count(1).Result} {new Box<int>(0).Count(2).Result} {Methods.Fetches().Result}");
                foreach (Func<int, Task> method in new Func<int, Task>[] { Methods.Visit, Methods.Order })
                {
                    for (int visit = 0; visit < 2; visit++)
                    {
                        try
                        {
                            method(visit).Wait();
                            Console.WriteLine("done waiting");
                        }
                        catch (AggregateException error)
                        {
                            Console.WriteLine(error.InnerException!.GetType().Name);
                        }
                    }
                }
                break;
            case "passed tasks":
                Console.WriteLine($"{Tasks.End(() => Tasks.Pass(5))} {Tasks.End(() => Tasks.Cached(0))} {Tasks.End(() => Tasks.Cached(1))} {Tasks.End(() => Tasks.Cached(2))}");
                Console.WriteLine($"{Tasks.Cached(1)!.IsCompletedSuccessfully} {Tasks.Direct().IsCompletedSuccessfully}");
                Console.WriteLine($"{Tasks.End(() => Tasks.Direct().AsTask())}, {Tasks.End(() => Tasks.Later(6).AsTask())}, {Tasks.End(Tasks.Pair)}, {Tasks.End(new Box<string>("").Size)}");
                for (int kind = 0; kind < 4; kind++)
                {
                    Console.WriteLine(Tasks.End(() => Tasks.Fail(kind)));
                }
                Console.WriteLine(Tasks.End(Tasks.Visitor));
                Console.WriteLine(Tasks.Await(5).Result);
                break;
            case "many passed tasks":
                Console.WriteLine(News.CountWrongTasks(async one => await Tasks.Pass(one) == one * 3 + 1 && await Tasks.Later(one) == -one - 1).Result);
                break;
            case "collections":
                Methods.Collect();
                break;
            case "bodies":
                Methods.Loop(3);
                Methods.Loop(0);
                Methods.Try(0);
                Methods.Try(5);
                Methods.Try(7);
                break;
            case "skips":
                string kept = "old";
                Methods.Skip(1, out kept);
                Console.WriteLine(kept);
                Methods.Skip(2, out kept);
                Console.WriteLine(kept);
                break;
            case "panic":
                Methods.Panic(13);
                Methods.Panic(14);
                Console.WriteLine($"spared {Methods.Spare(13)}");
                break;
            case "inline":
                // The JIT inlines the method once it is hot, and it is then missing on the stack.
                while (Methods.Outer(0) == nameof(Methods.Inner))
                {
                    Thread.Sleep(1);
                }
                Console.WriteLine(Methods.Outer(1));
                break;
            case "call":
                Console.WriteLine(Methods.Outer(2));
                break;
            default:
                throw new ArgumentException($"unknown scenario {scenario}");
        }
    }
}
