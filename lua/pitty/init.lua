local M = {}

local wincmds = {
	left = "h",
	down = "j",
	up = "k",
	right = "l",
}

local defaults = {
	keys = {
		left = "<C-h>",
		down = "<C-j>",
		up = "<C-k>",
		right = "<C-l>",
	},
}

M.config = vim.deepcopy(defaults)

local function socket()
	return vim.env.PITTY_SOCKET
end

local function notify_failure(message)
	vim.schedule(function()
		vim.notify("pitty: " .. message, vim.log.levels.WARN)
	end)
end

local function send(path, command)
	local pipe = vim.uv.new_pipe(false)
	pipe:connect(path, function(connect_err)
		if connect_err then
			pipe:close()
			notify_failure("could not connect to " .. path .. ": " .. connect_err)
			return
		end
		pipe:write(command .. "\n")
		local reply = ""
		pipe:read_start(function(read_err, chunk)
			if chunk then
				reply = reply .. chunk
				return
			end
			pipe:close()
			local status = vim.trim(reply):match("[^\n]*$")
			if read_err then
				notify_failure(read_err)
			elseif status ~= "ok" then
				notify_failure(status ~= "" and status or "no reply from pitty")
			end
		end)
	end)
end

function M.navigate(direction)
	local wincmd = wincmds[direction]
	if not wincmd then
		error("pitty: unknown direction " .. tostring(direction))
	end

	local window = vim.api.nvim_get_current_win()
	vim.cmd.wincmd(wincmd)
	local path = socket()
	if vim.api.nvim_get_current_win() == window and path then
		send(path, "focus " .. direction)
	end
end

function M.scrollback()
	vim.o.laststatus = 0
	vim.o.cmdheight = 0
	vim.o.ruler = false
	vim.o.showcmd = false
	vim.o.showmode = false
	vim.wo.scrolloff = 0
	vim.cmd("normal! zb")

	vim.keymap.set("n", "q", "<cmd>qa!<cr>", { buffer = true })
	local copy = require("vim.ui.clipboard.osc52").copy("+")
	vim.api.nvim_create_autocmd("TextYankPost", {
		buffer = 0,
		callback = function()
			local event = vim.v.event
			if event.operator == "y" then
				local lines = vim.list_extend({}, event.regcontents)
				if event.regtype == "V" then
					table.insert(lines, "")
				end
				copy(lines)
				vim.schedule(function()
					vim.cmd("qa!")
				end)
			end
		end,
	})
end

function M.setup(opts)
	M.config = vim.tbl_deep_extend("force", vim.deepcopy(defaults), opts or {})

	for direction, lhs in pairs(M.config.keys) do
		if lhs then
			vim.keymap.set("n", lhs, function()
				M.navigate(direction)
			end, { silent = true, desc = "Move to the window or pitty pane " .. direction })
		end
	end

	vim.api.nvim_create_user_command("PittyNavigate", function(command)
		M.navigate(command.args)
	end, {
		nargs = 1,
		complete = function()
			return vim.tbl_keys(wincmds)
		end,
	})
end

return M
