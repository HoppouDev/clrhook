// The program that the end-to-end tests attach to.
// It runs the scenario named on each line of its input, and prints "done" after each.

using System;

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
            default:
                throw new ArgumentException($"unknown scenario {scenario}");
        }
    }
}
