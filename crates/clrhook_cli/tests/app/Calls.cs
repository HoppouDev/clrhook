// The methods that hooks call, and those whose hooks do so.

using System;
using System.Collections.Generic;
using System.Runtime.CompilerServices;
using System.Threading.Tasks;

namespace MyApp;

/// <summary>Has players that a hook can only get with a call.</summary>
class Team(params Player[] players)
{
    private readonly List<Player> players = [.. players];

    internal Player? Find(string name) => players.Find(player => player.Name == name);
    internal int Add(Player player, Position place, int[] scores)
    {
        players.Add(player);
        Console.WriteLine($"{player} joins at {place} with {string.Join(' ', scores)}");
        return players.Count;
    }

    internal void Fail(string text) => throw new ArgumentException(text);
    internal T? First<T>() where T : Player => players.Find(player => player is T) as T;
    private void Hide() => players.Clear();
}

/// <summary>Has a value that a hook sets.</summary>
class Note<T>
{
    internal T? Text { get; set; }
    internal T? Title { get; init; }
}

internal static class Calls
{
    internal static int Tick(Team team, int number)
    {
        Console.WriteLine($"tick {number}");
        return number * 10;
    }

    internal static void Rest(int number) => Console.WriteLine($"rest {number}");
    internal static Player? Leader(Team team) => null;
    internal static string? Read(Note<string> note, int number) => note.Text;
    internal static int Search(Team team) => 1;

    // Returns whether many calls leave something behind, for which the hook has a megabyte of text each time.
    internal static bool Grows(Team team)
    {
        Search(team);
        long before = Environment.WorkingSet;
        for (int i = 0; i < 200; i++)
        {
            Search(team);
        }
        return Environment.WorkingSet - before > 100_000_000;
    }

    internal static string? Title(Note<string> note) => note.Title;
    internal static bool IsOptional(CompilerFeatureRequiredAttribute feature) => feature.IsOptional;

    internal static async Task<Position> Arrive(int number)
    {
        await Task.Yield();
        return new(1, number, 2);
    }
}
