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
