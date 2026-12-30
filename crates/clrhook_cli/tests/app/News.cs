// The methods for which hooks make new objects in arguments, structs, arrays and delegates.

using System;
using System.Threading;
using System.Threading.Tasks;

namespace MyApp;

/// <summary>A struct with a bit of everything, in no order that memory would have.</summary>
internal struct Parcel
{
    internal bool Open { get; init; }
    internal Load? Load { get; init; }
    internal byte Size { get; init; }
    internal string? Note { get; init; }
    internal Position Place { get; init; }
    internal int[]? Sizes { get; init; }
    internal (string?, int?) Entry { get; init; }
    internal Player? Owner { get; init; }

    public override readonly string ToString() => $"{Open} <{Load}> {Size} {Note} {Place} [{string.Join(',', Sizes ?? [])}] {Entry} {Owner}";
}

internal static class News
{
    internal static (string, int) Entry(int number) => ("old", number);
    internal static Parcel Ship(Player owner, int number) => default;
    internal static object? Wrap(int number) => null;

    internal static string Describe(string? text, Player player, Parcel parcel, int[] numbers, sbyte small, bool flag, IEntity entity, object? any) =>
        $"{text} {player} {parcel.Note} {parcel.Owner} {string.Join(',', numbers)} {small} {flag} {entity} {any}";

    internal static string Greet(Player player, string name) => $"{player} greets {name}";
    internal static Player Replace(Player player, object other) => player;
    internal static string? Label(int number) => number == 0 ? null : $"label {number}";
    internal static Load Pack(int number) => new($"load {number}");

    internal static string[]? Names(int count) => null;
    internal static string[][] Table(int count) => [];
    internal static int[][] Triangle(int count) => [];
    internal static Load?[] Loads(int count) => [];
    internal static bool[] Flags() => [];
    internal static (string?, int)[] Scores(string name) => [];
    internal static Player?[] Crew(Player first, Player? second) => [first, second];
    internal static string[] Swap(string first, string second) => [first, second];
    internal static IEntity?[] Entities(object any) => [];
    internal static string Join(string[] names, Player player) => $"{player}: {string.Join(' ', names)}";

    internal static async Task<Load?> Send(string label, int number)
    {
        await Task.Yield();
        return new($"{label} {number}");
    }

    // Does the same without blocking the threads that the tasks need.
    internal static async Task<int> CountWrongTasks(Func<int, Task<bool>> isRight)
    {
        int wrong = 0;
        await Parallel.ForAsync(0, 20_000, async (number, _) =>
        {
            if (number % 200 == 0)
            {
                GC.Collect(0);
            }
            if (!await isRight(number))
            {
                Interlocked.Increment(ref wrong);
            }
        });
        return wrong;
    }

    // Counts the wrong results of a method on some threads, while others force garbage collections.
    internal static int CountWrong(Func<int, bool> isRight)
    {
        int wrong = 0;
        Parallel.For(0, 20_000, number =>
        {
            if (number % 200 == 0)
            {
                GC.Collect(0);
            }
            if (!isRight(number))
            {
                Interlocked.Increment(ref wrong);
            }
        });
        return wrong;
    }
}
