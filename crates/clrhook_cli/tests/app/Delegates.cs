// Methods that take, return and call delegates.

using System;
using System.Collections.Generic;
using System.Threading;

namespace MyApp;

delegate void Change(ref int number, in Position place);

static class Delegates
{
    internal static int Apply(Func<int, int> change, int number) => change(number);
    internal static Func<string?, Player?, string> Naming() => (name, _) => name ?? "none";
    internal static Action<Position, bool> Moving() => (_, _) => { };
    internal static Comparison<string> Order() => (one, other) => string.CompareOrdinal(one, other);
    internal static Change Changing() => (ref int _, in Position _) => { };
    internal static Func<Player?, (string?, int)> Best() => _ => default;
    internal static Func<int, Load?[]> Loads() => _ => [];
    internal static object? Either(bool isNew) => null;
    internal static Action Failing() => () => { };
    internal static Dictionary<string, Func<int, int>[]> Table() => [];

    internal static int Register()
    {
        int called = 0;
        using CancellationTokenSource source = new();
        source.Token.Register(() => called++);
        source.Cancel();
        return called;
    }

    internal static string Caught(Func<object?> call)
    {
        try
        {
            return $"{call()}";
        }
        catch (Exception error)
        {
            return error.GetType().Name;
        }
    }
}

static class Closures
{
    internal static Func<string> Capture(int number, string text) => () => $"{text} {number}";
}

class Watcher<T>(T value)
{
    internal event Action<int>? Changed;

    internal string Raise(int number)
    {
        Changed?.Invoke(number);
        return $"{value} raised {number}";
    }
}
