// The classes and methods that the hooks of the tests are for.

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Numerics;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;

namespace MyApp;

enum Color : byte
{
    Red,
    Green = 200,
}

// It has room for padding between and after its fields.
struct Position(byte layer, double x, short y)
{
    byte layer = layer;
    double x = x;
    short y = y;

    internal void Move(short distance)
    {
        y += distance;
        Console.WriteLine($"moved to {this}");
    }

    public override readonly string ToString() => $"({layer} {x} {y})";
}

// It is too big for registers.
readonly record struct Big(long A, Position Inner, bool Flag);

struct Nest
{
    internal Hit Hit;
    internal int[]? Numbers;
}

// It is no plain data, and the runtime puts the object first.
struct Hit
{
    internal bool Fatal;
    internal int Amount;
    internal Player? Source { get; init; }

    internal readonly void Apply() => Console.WriteLine($"applied {this}");
    public override readonly string ToString() => $"({Source} {Amount} {Fatal})";
}

[StructLayout(LayoutKind.Explicit)]
struct Union
{
    [FieldOffset(0)] internal int Number;
    [FieldOffset(0)] internal float Same;
}

static class Methods
{
    internal static void Text(string? text) => Console.WriteLine($"{text?.Length} {text}");

    internal static void Arrays(int[] numbers, bool[] flags, Position[] positions, string?[]? names) =>
        Console.WriteLine($"{string.Join(' ', numbers)} | {string.Join(' ', flags)} | {string.Join(' ', positions)} | {string.Join(' ', names ?? [])}");

    internal static void Structs(Vector3 vector, Position position, Big big, Vector3 last) =>
        Console.WriteLine($"{vector} {position} {big} {last}");

    internal static void References(ref int number, out double result, in Position position, ref string? text, ref Color color) =>
        result = number / 2.0;

    internal static void Hits(Hit hit, ref Hit other, Union union) => Console.WriteLine($"{hit} {other} {union.Same}");
    internal static void Meet(Entity entity, IEntity other, object? any) => Console.WriteLine($"{entity} meets {other} and {any}");
    internal static void Team(Player?[] players) => Console.WriteLine(string.Join<Player?>(' ', players));

    internal static void Unions(Union union) => Console.WriteLine(union.Number);
    internal static void Spans(Span<int> span, int? number) => Console.WriteLine($"{span.Length} {number}");

    // Hands short-lived objects to a hook on some threads, while the garbage collector moves them.
    internal static void Collect()
    {
        bool done = false;
        Thread[] workers = new Thread[4];
        for (int i = 0; i < workers.Length; i++)
        {
            int worker = i;
            workers[i] = new(() =>
            {
                for (int round = 0; !Volatile.Read(ref done); round++)
                {
                    Check($"{worker} {round}", [worker, round]);
                }
            });
            workers[i].Start();
        }
        for (int i = 0; i < 100; i++)
        {
            GC.Collect(0);
        }
        Volatile.Write(ref done, true);
        foreach (Thread worker in workers)
        {
            worker.Join();
        }
        Console.WriteLine("collected");
    }

    internal static void Check(string text, long[] numbers)
    {
        if (text != $"{numbers[0]} {numbers[1]}")
        {
            Console.WriteLine($"{text} is wrong");
        }
    }

    internal static void Numbers(sbyte a, byte b, short c, ushort d, int e, uint f, long g, ulong h, nint i, nuint j, float k, double l, bool m, char n, Color o, DayOfWeek p) =>
        Console.WriteLine($"{a} {b} {c} {d} {e} {f} {g} {h} {i} {j} {k} {l} {m} {n} {o} {p}");

    internal static void Change(sbyte a, ushort b, long c, float d, double e, bool f, char g, Color h, Position i, Big j, int k) =>
        Console.WriteLine($"{a} {b} {c} {d} {e} {f} {g} {h} {i} {j} {k}");

    internal static void Pick(int number) => Console.WriteLine($"int {number}");
    internal static void Pick(long number) => Console.WriteLine($"long {number}");
    internal static void Pick(char letter) => Console.WriteLine($"char {letter}");
    internal static void Pick(string text) => Console.WriteLine($"string {text}");

    internal static void Say(object value) => Console.WriteLine(value);
    internal static void Say(string text) => Console.WriteLine(text);

    // Its first instruction is where the loop jumps back to.
    internal static void Loop(int count)
    {
        do
        {
            Console.WriteLine($"{count} left");
            count--;
        }
        while (count > 0);
    }

    // Its first instruction is inside of the block.
    internal static void Try(int number)
    {
        try
        {
            Console.WriteLine(10 / number);
        }
        catch (DivideByZeroException)
        {
            Console.WriteLine("no result");
        }
    }

    internal static void Skip(int number, out string result)
    {
        result = "new";
        Console.WriteLine($"ran {number}");
    }

    // It returns from two places, one of them after a block, and can also end without a result.
    internal static int Divide(int number)
    {
        if (number < 0)
        {
            return -1;
        }
        try
        {
            return 10 / number;
        }
        finally
        {
            Console.WriteLine("divided");
        }
    }

    internal static string? NameOf(Player? player) => player?.Name;
    internal static bool IsRed(Color color) => color == Color.Red;
    internal static ref int First(int[] numbers) => ref numbers[0];
    internal static ref readonly int Last(ref readonly int other, int[] numbers) => ref numbers[^1];
    internal static Vector3 Scale(Vector3 vector, float factor) => vector * factor;
    internal static Big Grow(long number) => new(number, new(1, 2, 3), true);

    // It returns from two places, and prints when it runs.
    internal static sbyte Shrink(int number)
    {
        Console.WriteLine($"shrink {number}");
        if (number > 100)
        {
            return 100;
        }
        return (sbyte)number;
    }

    internal static long Spare(int number) => number;
    internal static double Half(int number) => number / 2.0;
    internal static bool IsOdd(int number) => number % 2 != 0;
    internal static Color Paint(int number) => number > 100 ? Color.Green : Color.Red;
    internal static Position Place(int number) => new(1, number, 2);

    internal static Player? Rival(Player first, Player second) => first;
    internal static IEntity Nearest(Player player, Rock rock) => player;
    internal static int[] Longest(int[] first, int[] second) => first;
    internal static string? Title(Player player, string? fallback) => fallback;
    internal static Player Clone(Player player, string name) => new(name);

    internal static string Motto(int number) => "Grüße";
    internal static string Echo(int number) => $"{number} {number + 1}";
    internal static object Any(int number) => number;

    // Makes strings on some threads, while others force garbage collections.
    internal static int Echoes()
    {
        int wrong = 0;
        Parallel.For(0, 8, worker =>
        {
            for (int i = 0; i < 20_000; i++)
            {
                if (Echo(i) != $"<{i} {i + 1}>")
                {
                    Interlocked.Increment(ref wrong);
                }
                if (i % 200 == 0)
                {
                    GC.Collect(0);
                }
            }
        });
        return wrong;
    }

    internal static int? Half(int? number) => number / 2;
    internal static (byte, double) Split(int number) => ((byte)number, number / 4.0);
    internal static KeyValuePair<Position, Color> Enter((string Name, int Number) named) => new(new(1, 2, 3), Color.Red);

    internal static (string?, int) Best(string? name, string? other) => (name, 4);
    internal static string Aim(Hit hit, Player? other) => hit.ToString();
    internal static KeyValuePair<string, IEntity?> Own(string name, object? value) => new(name, null);
    internal static Nest Fill(Player source, object numbers) => new() { Hit = new(), Numbers = null };

    internal static (int?, int) Pair(int number) => (number == 0 ? null : number, number);
    internal static (Vector3, int) Spot() => (new(1, 2, 3), 4);
    internal static (string[]?, List<int>?) Lists(object? names, object? numbers) => (null, null);
    internal static KeyValuePair<Color?, (int, Player?)> Deep(Player player) => new(Color.Red, (3, null));
    internal static Locked Locked() => new(1);
    internal static KeyValuePair<int, Locked> Locks() => new(1, new(2));
    internal static CancellationToken Token(object? source) => default;

    internal static Load? Load(object owner, string text, int number) => null;
    internal static object? Make(int number) => null;
    internal static Exception? Failure(string? text) => null;
    internal static int[]? Sizes(int number) => null;
    internal static Position[] Positions() => [];
    internal static IEntity Newcomer() => new Rock();

    // Makes objects with others in them on some threads, while others force garbage collections.
    internal static int Loads()
    {
        int wrong = 0;
        bool running = true;
        Thread collector = new(() =>
        {
            while (Volatile.Read(ref running))
            {
                GC.Collect(0);
            }
        });
        collector.Start();
        Parallel.For(0, 40000, number =>
        {
            if (Load($"{number}", $"text {number}", number)?.ToString() != $"load {number} {number} [{number}] ({number}, ) Green True 0.5 < {number}  [] (, text {number}) Red False 1 <>>")
            {
                Interlocked.Increment(ref wrong);
            }
        });
        Volatile.Write(ref running, false);
        collector.Join();
        return wrong;
    }

    // Changes structs on some threads, while others force garbage collections.
    internal static int Swaps()
    {
        int wrong = 0;
        Parallel.For(0, 8, worker =>
        {
            for (int i = 0; i < 20_000; i++)
            {
                if (Best("no", $"{i}") != ($"{i}", 8))
                {
                    Interlocked.Increment(ref wrong);
                }
                if (i % 200 == 0)
                {
                    GC.Collect(0);
                }
            }
        });
        return wrong;
    }

    // It has local variables of its own, also one of the type that it returns.
    internal static Hit Strike(Player source, int amount)
    {
        Hit hit = new() { Source = source };
        for (int i = 0; i < amount; i++)
        {
            hit.Amount += i;
            hit.Fatal = !hit.Fatal;
        }
        return hit;
    }

    internal static async Task<int> Wait(int number)
    {
        await Task.Yield();
        return number * 2;
    }

    internal static async Task<string?> Fetch(string text)
    {
        await Task.Yield();
        return text;
    }

    internal static async Task<string?> Fetch(int number)
    {
        await Task.Yield();
        return $"{number}";
    }

    // Its own code also gives a value to a task.
    internal static async ValueTask<int> Relay()
    {
        TaskCompletionSource<int> source = new();
        source.SetResult(1);
        try
        {
            return await source.Task;
        }
        finally
        {
            await Task.Yield();
        }
    }

    internal static async Task<(int?, string?)> Pack(int number) => (number, null);
    internal static async Task<IEntity> Visit(int number) => await Task.FromResult(new Rock());
    internal static async Task<Load?> Order(int number) => await Task.FromResult<Load?>(null);
    internal static async Task Rest(int number) => await Task.Yield();
    internal static Task<int> Pass(int number) => Wait(number);

    // Changes the values of many tasks, while others force garbage collections.
    internal static async Task<int> Fetches()
    {
        int wrong = 0;
        await Parallel.ForAsync(0, 20000, async (number, _) =>
        {
            if (number % 200 == 0)
            {
                GC.Collect(0);
            }
            if (await Fetch($"{number}") != $"<{number}>")
            {
                Interlocked.Increment(ref wrong);
            }
        });
        return wrong;
    }

    internal static void Panic(int number) => Console.WriteLine($"survived {number}");

    internal static string Outer(int number) => Inner(number);
    internal static string Inner(int number) => new StackFrame().GetMethod()!.Name;

    internal static void Wrap<T>(ValueTuple<T> wrapped) => Console.WriteLine(wrapped);
    internal static void Generic<T>(T value) => Console.WriteLine(value);
}

interface IEntity;

abstract class Thing<T>
{
    internal T? Tag = default;
    internal int Level = 3;
}

abstract class Entity : Thing<string>, IEntity
{
    protected bool alive = true;

    internal abstract void Move(int distance);
}

class Rock : Entity
{
    internal Player? Owner = null;

    internal override void Move(int distance) => Console.WriteLine($"the rock moves {distance}");
    public override string ToString() => "a rock";
}

class Player(string name) : Entity
{
    internal static int Count = 1;
    internal Position Place = new(1, 2, 3);
    internal int[] Scores = [10, 20];
    internal Hit Last;
    internal char Rank = 'A';
    internal Entity? Friend;
    internal string Name { get; private set; } = name;
    internal double Health { get; init; } = 99.5;

    internal void Show() => Console.WriteLine($"{Level} {alive} {Place} {string.Join(' ', Scores)} {Last} {Rank} {Friend} {Name} {Health}");
    internal void Greet(Player? other) => Console.WriteLine($"{Name} greets {other?.Name ?? "nobody"}");
    internal void Follow(Player? other) => Console.WriteLine($"{Name} follows {other?.Name ?? "nobody"}");

    internal void Rename(string name)
    {
        Name = name;
        Console.WriteLine($"now {Name}");
    }

    internal override void Move(int distance) => Console.WriteLine($"{Name} moves {distance}");
    public override string ToString() => Name;

    internal static class Stats
    {
        internal static void Reset(int level) => Console.WriteLine($"level {level}");
    }
}

class Boss(string name) : Player(name);

class Pair<TFirst, TSecond>(TFirst first, TSecond second)
{
    internal TFirst First = first;
    internal TSecond[] Others = [second, second];
    internal string? Label = "label";
}

class Swapped<T>(T one, int two) : Pair<int, T>(two, one);

class Numbers() : Swapped<short>(6, 5)
{
    internal void Show()
    {
        Others[1]++;
        Print();
    }

    internal void Print() => Console.WriteLine($"{First} {Others.Length} {Label}");
}

class Box<T>(T value)
{
    internal async Task<int> Count(int start)
    {
        await Task.Yield();
        return start + 1;
    }

    internal async Task<T> Take()
    {
        await Task.Yield();
        return value;
    }

    internal string Peek() => $"in the box is {value}";
    internal Task<T> Keep() => Task.FromResult(value);
    internal Task<int> Size() => Task.FromResult(1);
    internal void Open(int times) => Console.WriteLine($"{value} {times}");
    public override string ToString() => $"{value}";
}

/// <summary>A struct with an object that no other class can name.</summary>
internal readonly struct Locked
{
    private readonly Key key;

    internal Locked(int number) => key = new Key(number);

    public override string ToString() => $"{key?.Number}";

    private sealed class Key(int number)
    {
        internal int Number => number;
    }
}

/// <summary>A class whose constructor takes a bit of everything.</summary>
internal sealed class Load(string? label, int count, object? owner, int[] sizes, (int?, string?) pair, Color color, bool open, double weight, Load? inner)
{
    internal Load(string label) : this(label, 0, null, [], default, Color.Red, false, 0, null)
    {
        if (label.Length == 0)
        {
            throw new ArgumentException("no label");
        }
    }

    public override string ToString() => $"{label} {count} {owner} [{string.Join(',', sizes)}] {pair} {color} {open} {weight} <{inner}>";
}

/// <summary>A class that makes its only object itself.</summary>
internal sealed class Single
{
    internal static readonly Single One = new();

    private Single()
    {
    }
}
