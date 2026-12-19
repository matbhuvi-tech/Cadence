import tempfile, unittest
from pathlib import Path
from types import SimpleNamespace
import tamil_collection as c

class StorageTests(unittest.TestCase):
    def test_bounded_staging(self):
        with tempfile.TemporaryDirectory() as d:
            base=Path(d); source=base/'source'; root=base/'work'
            source.mkdir(); root.mkdir(); (root/'audio').mkdir()
            for i in range(5): (source/f'{i}.wav').write_bytes(bytes([i])*1024)
            args=SimpleNamespace(stage_quota_gib=2048/c.GIB,min_free_gib=1/c.GIB,mib_per_sec=32)
            for t in c.scan(source):
                c.stage_one(root,source,t,args)
                self.assertLessEqual(c.used(root),2048)
                self.assertEqual(c.local_path(root,t).read_bytes(),(source/t['source']).read_bytes())
                c.local_path(root,t).unlink()
            self.assertEqual(len(list(source.iterdir())),5)
            self.assertEqual(c.used(root),0)
            t=c.scan(source)[0]; args.stage_quota_gib=512/c.GIB
            with self.assertRaisesRegex(RuntimeError,'quota'): c.stage_one(root,source,t,args)
            self.assertEqual(c.used(root),0)
            args.stage_quota_gib=2048/c.GIB; args.min_free_gib=10**9
            with self.assertRaisesRegex(RuntimeError,'Low disk'): c.stage_one(root,source,t,args)
            self.assertEqual(c.used(root),0)

if __name__=='__main__': unittest.main()
