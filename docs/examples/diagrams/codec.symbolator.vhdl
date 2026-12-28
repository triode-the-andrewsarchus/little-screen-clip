library ieee;
use ieee.std_logic_1164.all;

package codec_cells is
  component mixer
    generic (SAMPLE_BITS : positive := 16);
    port (
      --# {{clocks|Timing}}
      clk : in std_logic;
      enable : in std_logic;
      --# {{data|Samples}}
      left_in, right_in : in std_logic_vector(SAMPLE_BITS-1 downto 0);
      mixed : out std_logic_vector(SAMPLE_BITS downto 0)
    );
  end component mixer;

  component formatter
    generic (SAMPLE_BITS : positive := 16);
    port (
      --# {{control|Input}}
      sample_in : in std_logic_vector(SAMPLE_BITS-1 downto 0);
      valid : in std_logic;
      --# {{data|Packed output}}
      packet : out std_logic_vector(0 to SAMPLE_BITS-1);
      serial : out std_logic
    );
  end component formatter;
end package;
