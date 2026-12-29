package appdb

import (
	"path/filepath"
	"sync"
	"testing"
)

// Transactions that read and then write must queue behind other writers, not
// fail with SQLITE_BUSY.
func TestConcurrentReadThenWrite(t *testing.T) {
	db, err := Open(filepath.Join(t.TempDir(), "app.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	if _, err := db.Exec(`CREATE TABLE c (n INTEGER); INSERT INTO c VALUES (0)`); err != nil {
		t.Fatal(err)
	}
	const workers, each = 8, 25
	var wg sync.WaitGroup
	for range workers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for range each {
				tx, err := db.Begin()
				if err != nil {
					t.Error(err)
					return
				}
				var n int
				if err = tx.QueryRow(`SELECT n FROM c`).Scan(&n); err == nil {
					_, err = tx.Exec(`UPDATE c SET n = ?`, n+1)
				}
				if err == nil {
					err = tx.Commit()
				}
				tx.Rollback()
				if err != nil {
					t.Error(err)
					return
				}
			}
		}()
	}
	wg.Wait()
	var n int
	if err := db.QueryRow(`SELECT n FROM c`).Scan(&n); err != nil || n != workers*each {
		t.Errorf("n = %d (%v), want %d", n, err, workers*each)
	}
}
