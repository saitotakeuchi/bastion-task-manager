// Bastion app.js — SSE event handling and kanban drag-and-drop

document.addEventListener('DOMContentLoaded', function() {
    initKanban();
});

// Initialize SortableJS on kanban columns
function initKanban() {
    document.querySelectorAll('.card-list').forEach(function(el) {
        if (typeof Sortable !== 'undefined') {
            new Sortable(el, {
                group: 'kanban',
                animation: 150,
                ghostClass: 'sortable-ghost',
                dragClass: 'sortable-drag',
                onEnd: function(evt) {
                    var taskId = evt.item.dataset.taskId;
                    var newStatus = evt.to.dataset.status;
                    if (!taskId || !newStatus) return;

                    fetch('/api/v1/tasks/' + taskId, {
                        method: 'PATCH',
                        headers: { 'Content-Type': 'application/json' },
                        body: JSON.stringify({ status: newStatus })
                    }).then(function(res) {
                        if (!res.ok) {
                            // Snap back on failure
                            evt.from.insertBefore(evt.item, evt.from.children[evt.oldIndex] || null);
                            res.json().then(function(data) {
                                alert('Cannot move: ' + (data.error ? data.error.message : 'Unknown error'));
                            });
                        }
                    }).catch(function() {
                        evt.from.insertBefore(evt.item, evt.from.children[evt.oldIndex] || null);
                    });
                }
            });
        }
    });
}

// SSE handling — refresh sections when events arrive
function setupSSE() {
    var source = new EventSource('/api/v1/events');

    source.addEventListener('task_created', function() {
        refreshDashboard();
        refreshBoard();
    });

    source.addEventListener('task_updated', function() {
        refreshDashboard();
        refreshBoard();
    });

    source.addEventListener('task_deleted', function() {
        refreshDashboard();
        refreshBoard();
    });

    source.addEventListener('task_claimed', function() {
        refreshDashboard();
        refreshBoard();
    });

    source.addEventListener('task_completed', function() {
        refreshDashboard();
        refreshBoard();
    });

    source.addEventListener('refresh', function() {
        window.location.reload();
    });

    source.onerror = function() {
        // Reconnect after 5s
        setTimeout(setupSSE, 5000);
        source.close();
    };
}

function refreshDashboard() {
    var el = document.getElementById('dashboard-content');
    if (el) htmx.ajax('GET', '/', { target: '#dashboard-content', swap: 'innerHTML' });
}

function refreshBoard() {
    var el = document.getElementById('board-content');
    if (el) htmx.ajax('GET', '/board', { target: '#board-content', swap: 'innerHTML' });
}

// Inline task status update
function updateTaskStatus(taskId, newStatus) {
    fetch('/api/v1/tasks/' + taskId, {
        method: 'PATCH',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ status: newStatus })
    }).then(function(res) {
        if (!res.ok) {
            res.json().then(function(data) {
                alert('Cannot update: ' + (data.error ? data.error.message : 'Unknown error'));
                window.location.reload();
            });
        }
    }).catch(function() {
        alert('Network error');
        window.location.reload();
    });
}

// Start SSE if htmx is loaded
if (typeof htmx !== 'undefined') {
    document.addEventListener('DOMContentLoaded', setupSSE);
}
