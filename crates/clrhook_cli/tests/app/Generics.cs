// Methods whose parameters and results are of a type `T`.

using System;
using System.Threading.Tasks;

namespace MyApp;

static class Generics
{
    internal static void Show<T>(T value) => Console.WriteLine($"{typeof(T).Name} {value}");
    internal static T Same<T>(T value) => value;
    internal static T Pick<T>(T first, T second) => first;
    internal static T Text<T>(T value) => value;
    internal static T?[] Row<T>(T value) => [value];
    internal static object? Any(object? value) => value;
    internal static object? Any<T>(T value) => value;
    internal static int Narrow<T>(T value)
        where T : allows ref struct => 1;

    internal static async Task<T> Later<T>(T value)
    {
        await Task.Yield();
        return value;
    }
}

class Shelf<T>
{
    internal enum Size : byte
    {
        Small,
        Large = 200,
    }

    internal static string Label(Size size) => $"{size} for {typeof(T).Name}";
    internal static Size Next(Size size) => size;
}

class Cell<T>(T value)
{
    private T value = value;

    internal void Set(T other) => value = other;
    internal T Get() => value;
}
