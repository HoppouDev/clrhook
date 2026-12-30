// Methods that return the tasks of others without being `async`.

using System;
using System.Threading;
using System.Threading.Tasks;

namespace MyApp;

static class Tasks
{
    internal static Task<int> Pass(int number) => Slow(number);
    internal static Task<string?>? Cached(int kind)
    {
        if (kind == 0)
        {
            return null;
        }
        return kind == 1 ? Task.FromResult<string?>("ready") : Task.FromResult<string?>(null);
    }

    internal static ValueTask<Load> Direct() => new(new Load("direct"));
    internal static ValueTask<int> Later(int number) => new(Slow(number));
    internal static Task<(int?, string?)> Pair() => Task.FromResult<(int?, string?)>((1, "one"));
    internal static Task<IEntity> Visitor() => Task.FromResult<IEntity>(new Rock());

    internal static Task<int> Fail(int kind) => kind switch
    {
        0 => Task.FromException<int>(new FormatException()),
        1 => Task.FromCanceled<int>(new CancellationToken(true)),
        2 => SlowFailure(),
        _ => throw new ArgumentException("no task"),
    };

    // Waits for them without having the tasks themselves, for which .NET 11 has a way of its own.
    internal static async Task<string> Await(int number) =>
        $"{await Pass(number)} {await Later(number)} {await Cached(1)!} {(await Pair()).Item1} {await new Box<string>("").Size()}";

    private static async Task<int> Slow(int number)
    {
        await Task.Delay(1);
        return number;
    }

    private static async Task<int> SlowFailure()
    {
        await Task.Delay(1);
        throw new FormatException();
    }

    // Says how a task ends, after changing nothing about it.
    internal static string End<T>(Func<Task<T>?> make)
    {
        try
        {
            Task<T>? task = make();
            return task is null ? "null" : $"{task.GetAwaiter().GetResult()} {task.Status}";
        }
        catch (Exception error)
        {
            return error.GetType().Name;
        }
    }
}
