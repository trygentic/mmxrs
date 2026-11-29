"""Exercise rollback and preservation at the private pack installation boundary."""
import argparse
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import mhx_expansion_install as install


class ExpansionTransactionTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()
        self.runtime = self.root / 'live'
        (self.runtime / 'x').mkdir(parents=True)
        (self.runtime / 'x/approved.bin').write_bytes(b'approved hero animation')
        self.enemies = self.root / 'enemies'
        self.enemies.mkdir()
        (self.enemies / 'enemy_pack.json').write_text(json.dumps({'format':'mmx-npc-pack','complete':True}))
        self.stages = self.root / 'stages'
        self.stages.mkdir()
        (self.stages / 'stage_pack.json').write_text(json.dumps({'format':'mhx-stage-pack-v1','complete':True}))
        self.staged = self.root / 'staged'
        self.before = install.tree(self.runtime)

    def stage(self):
        install.stage(argparse.Namespace(base=self.runtime,enemies=self.enemies,stages=self.stages,output=self.staged))

    def install_args(self):
        manifest = json.loads((self.staged / 'expansion_manifest.json').read_text())
        audit = self.root / 'audit.json'
        audit.write_text(json.dumps({'complete':True,'pack_files_unchanged':True,
            'pack_tree_sha256':manifest['staged_tree_sha256']}))
        ready = self.root / 'ready.json'
        ready.write_text(json.dumps({'passed':True,'presentation_only':True,
            'staged_tree_sha256':manifest['staged_tree_sha256'],'audit_receipts':[str(audit)]}))
        backup = self.root / 'backup.json'
        backup.write_text(json.dumps({'complete':True}))
        return argparse.Namespace(staged=self.staged,runtime=self.runtime,ready=ready,backup_manifest=backup)

    def test_swap_failure_restores_all_original_character_bytes(self):
        self.stage()
        args = self.install_args()
        replace = install.os.replace
        def fail_candidate(source, target):
            if '.expansion-candidate-' in str(source) and Path(target) == self.runtime:
                raise OSError('injected rename failure')
            return replace(source,target)
        with patch.object(install.os,'replace',side_effect=fail_candidate):
            with self.assertRaisesRegex(OSError,'injected rename failure'):
                install.install(args)
        self.assertEqual(install.tree(self.runtime),self.before)
        self.assertFalse((self.runtime / 'enemy_pack.json').exists())
        self.assertFalse(list(self.root.glob('*.lock')))

    def test_changed_live_work_is_preserved_and_rejected_before_swap(self):
        self.stage()
        args = self.install_args()
        (self.runtime / 'x/approved.bin').write_bytes(b'new user work after staging')
        changed = install.tree(self.runtime)
        with self.assertRaisesRegex(ValueError,'live pack changed'):
            install.install(args)
        self.assertEqual(install.tree(self.runtime),changed)
        self.assertFalse((self.runtime / 'enemy_pack.json').exists())

    def test_expansion_cannot_replace_an_existing_hero(self):
        (self.enemies / 'x').mkdir()
        (self.enemies / 'x/approved.bin').write_bytes(b'unrelated replacement')
        with self.assertRaisesRegex(ValueError,'replace existing character data'):
            self.stage()
        self.assertEqual(install.tree(self.runtime),self.before)
        self.assertFalse(self.staged.exists())

    def test_an_earlier_preview_audit_cannot_approve_the_new_pack(self):
        self.stage()
        args = self.install_args()
        (self.root / 'audit.json').write_text(json.dumps({'complete':True,
            'pack_files_unchanged':True,'pack_tree_sha256':'different preview pack'}))
        with self.assertRaisesRegex(ValueError,'exact staged pack'):
            install.install(args)
        self.assertEqual(install.tree(self.runtime),self.before)

    def test_success_keeps_old_character_files_and_a_verified_rollback(self):
        self.stage()
        install.install(self.install_args())
        receipt = json.loads((self.runtime / 'expansion_install_receipt.json').read_text())
        self.assertTrue(receipt['passed'])
        self.assertEqual(install.tree(Path(receipt['rollback'])),self.before)
        current = install.tree(self.runtime)
        for key, value in self.before.items():
            self.assertEqual(current[key],value)
        self.assertTrue((self.runtime / 'enemy_pack.json').is_file())
        self.assertTrue((self.runtime / 'stage_pack.json').is_file())

    def test_a_private_verification_subset_cannot_be_staged_for_install(self):
        (self.enemies / 'enemy_pack.json').write_text(json.dumps({'format':'mmx-npc-pack',
            'complete':True,'coverage':{'complete_requested_scope':False}}))
        with self.assertRaisesRegex(ValueError,'private verification subset'):
            self.stage()
        self.assertEqual(install.tree(self.runtime),self.before)


if __name__ == '__main__':
    unittest.main()
