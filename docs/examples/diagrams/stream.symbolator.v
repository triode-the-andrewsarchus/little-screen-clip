module stream_adapter #(
  parameter DATA_WIDTH = 16,
  parameter TAG_BITS = 4
) (
  //# {{clocks|Clock and reset}}
  input wire clk,
  input wire reset_n,
  //# {{control|Receiver}}
  input wire [DATA_WIDTH-1:0] rx_data,
  input wire [TAG_BITS-1:0] rx_tag,
  input wire rx_valid,
  output wire rx_ready,
  //# {{data|Transmitter}}
  output wire [DATA_WIDTH-1:0] tx_data,
  output wire [TAG_BITS-1:0] tx_tag,
  output wire tx_valid,
  input wire tx_ready
);
endmodule
