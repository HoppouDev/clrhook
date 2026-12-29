// The classes and methods that the hooks of the tests are for.

using System;
using System.Diagnostics;

namespace MyApp;

enum Color : byte
{
    Red,
    Green = 200,
}

static class Methods
{
    internal static void Numbers(sbyte a, byte b, short c, ushort d, int e, uint f, long g, ulong h, nint i, nuint j, float k, double l, bool m, char n, Color o, DayOfWeek p) =>
        Console.WriteLine($"{a} {b} {c} {d} {e} {f} {g} {h} {i} {j} {k} {l} {m} {n} {o} {p}");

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

    internal static void Panic(int number) => Console.WriteLine($"survived {number}");

    internal static string Outer(int number) => Inner(number);
    internal static string Inner(int number) => new StackFrame().GetMethod()!.Name;

    internal static void Generic<T>(T value) => Console.WriteLine(value);
}

abstract class Entity
{
    internal abstract void Move(int distance);
}

class Player(string name) : Entity
{
    internal string Name { get; private set; } = name;

    internal void Greet(Player? other) => Console.WriteLine($"{Name} greets {other?.Name ?? "nobody"}");
    internal void Follow(Player? other) => Console.WriteLine($"{Name} follows {other?.Name ?? "nobody"}");

    internal void Rename(string name)
    {
        Name = name;
        Console.WriteLine($"now {Name}");
    }

    internal override void Move(int distance) => Console.WriteLine($"{Name} moves {distance}");

    internal static class Stats
    {
        internal static void Reset(int level) => Console.WriteLine($"level {level}");
    }
}

class Box<T>(T value)
{
    internal void Open(int times) => Console.WriteLine($"{value} {times}");
}
