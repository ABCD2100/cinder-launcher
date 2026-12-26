// Local regression executable. It cannot open a title or call a game runtime.
using System;
using System.IO;
using System.Diagnostics;
using System.Threading;
using System.Security.Cryptography;
using System.Linq;
using System.Collections;

class Stub {
    static string Env(string name) { return Environment.GetEnvironmentVariable(name); }
    static string Digest(string exe) {
        using (var h=SHA256.Create()) using (var s=File.OpenRead(exe))
            return BitConverter.ToString(h.ComputeHash(s)).Replace("-","").ToLowerInvariant();
    }
    static int Main(string[] args) {
        string data=Env("CINDER_DATA_DIR"), cache=Env("CINDER_CACHE_DIR"), which=Env("NEXT_FIXTURE");
        if(which==null || data==null || !data.Contains(@"\Cinder\runs\") || !data.EndsWith(@"\data")
           || !cache.EndsWith(@"\Cinder\isolated\cache") || File.ReadAllText(Path.Combine(data,"seed.txt"))!="initial"
           || args.Length!=5 || args[0]!="run" || !args[1].EndsWith(@"\stub game\game_scarlett_master.exe")
           || File.ReadAllText(args[1])!="stub" || args[2]!="--execute" || args[3]!="--" || args[4]!="-skipToIIS") return 94;
        Console.OutputEncoding=new System.Text.UTF8Encoding(false);
        string exe=System.Reflection.Assembly.GetExecutingAssembly().Location;
        string mode=Env("CINDER_CARD_TIMES")=="1" ? "card" :
                    Env("NEXT_PSO_OBSERVE")=="1" ? "pso" : Env("CPU5_DIAG_MODE");
        Console.WriteLine("cinder         build dev (synthetic), commit "+(which=="mismatch" ? "wrong" : "v1.0.2"));
        Console.WriteLine("exe            cinder.exe "+new FileInfo(exe).Length+" bytes, SHA-256 "+Digest(exe));
        var keys=Environment.GetEnvironmentVariables().Keys.Cast<string>().Where(k=>k.StartsWith("CINDER_")).OrderBy(k=>k);
        Console.WriteLine("launch         no --console --execute 1 arguments for the title; "+String.Join(" ",keys.Select(k=>k+"="+(Env(k).Contains(@"\")?"<path>":Env(k)))));
        Console.WriteLine("中文原始流。"+mode);
        string marker=Path.Combine(data,"cold.txt");
        bool cold=(which=="cold"&&!File.Exists(marker)) || which=="twice" || which=="gpu" || which=="timeout" ||
                  which=="bare73" || which=="archive" || which=="merge" || which=="badgate" || which=="mismatch";
        int id=Process.GetCurrentProcess().Id;
        Console.Error.WriteLine("safe entry: menu driver calls complete=true wall_ms="+(which=="badgate" ? "80000" : "90000")+" cached_ms=120000 uncached_ms=0 calls=32 slow=32");
        Console.Error.WriteLine("recording threads: 6 (stub)");
        Console.Error.WriteLine("host pipeline workers: started workers=8 while_held=8");
        if(cold) {
            File.WriteAllText(marker,"done");
            if(which=="gpu") Console.Error.WriteLine("cinder: host GPU failure: 0x887A0005; device removed: 0x887A0006");
            if(which=="timeout") {
                Console.Error.WriteLine("safe entry: preload drain timed out pending=1");
                return 74;
            }
            if(which!="bare73") Console.Error.WriteLine("safe entry: cold hold drained before input made=1 driver_us=120000000");
            if(which=="archive") {
                string path=Path.Combine(Path.GetDirectoryName(data),"attempt-1","sessions");
                File.WriteAllText(path,"blocked");
            }
            return 73;
        }
        if(which=="abnormal") { Console.Error.WriteLine("unexpected stop"); return 17; }
        string fixture=Path.Combine(Directory.GetCurrentDirectory(),"template-"+mode+".txt");
        Console.Error.Write(File.ReadAllText(fixture).Replace("pid=777","pid="+id));
        Console.Error.Flush();
        Thread.Sleep(which=="linger"?5500:which=="sample"?2500:350);
        return 0;
    }
}
