// Garbage collections for the scenarios, which use this class instead of the one from .NET.

using System.Threading;

namespace MyApp;

internal static class GC
{
    // Without the pause, a thread that only collects never lets the others go on.
    internal static void Collect(int generation)
    {
        System.GC.Collect(generation);
        Thread.Sleep(1);
    }
}
