// The program that the end-to-end tests attach to.
// It runs the scenario named on each line of its input, and prints "done" after each.

using System;
using System.Threading;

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
            case "bodies":
                Methods.Loop(3);
                Methods.Try(0);
                Methods.Try(5);
                break;
            case "panic":
                Methods.Panic(13);
                Methods.Panic(14);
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
